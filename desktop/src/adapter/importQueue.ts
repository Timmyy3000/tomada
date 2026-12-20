import type { Id, MediaAsset } from "../domain/types";
import { now, record } from "../app/perf";

/**
 * Background import, one tile per file.
 *
 * `enqueue` is synchronous: every file gets a tile at once, in the order given.
 * The client's per-file work then runs in the background. Each step a client
 * takes (copy into the workspace, read or index the file) goes through `step`,
 * which shows the step on the tile, holds a slot of that step's concurrency
 * limit while it runs, and records it in the perf trace.
 *
 * Nothing disappears silently: a file either becomes an asset ("ready" event,
 * then its tile is removed because the asset row takes its place) or its tile
 * stays as "failed" with the reason, until it is retried or dismissed.
 */

export type ImportStage = "queued" | "copying" | "reading" | "ready" | "failed";
/** The steps a client can run for one file. */
export type ImportStep = "copying" | "reading";

export type ImportSource = { name: string; file: File; path?: undefined } | { name: string; path: string; file?: undefined };

/** Runs `fn` as step `stage` of the file: shown on its tile, under the step's limit, traced. */
export type StepRunner = <T>(stage: ImportStep, fn: () => Promise<T>) => Promise<T>;

/** One file's whole import, as the client does it. Throws with a plain-words reason. */
export type ImportOne = (projectId: Id, source: ImportSource, step: StepRunner) => Promise<MediaAsset>;

export interface ImportTile {
  key: string;
  projectId: Id;
  name: string;
  stage: ImportStage;
  /** Why it failed, in plain words. */
  reason?: string;
  /** False when trying again can't help (an unsupported file type). */
  retryable: boolean;
  /** Stable order: the time it was queued, plus its position in the batch. Becomes the asset's addedAt. */
  addedAt: number;
  batch: number;
  /** perf clock (`now()`) when it was queued, for the trace. */
  queuedAt: number;
}

/** An error that retrying won't fix, such as an unsupported file type. */
export class ImportRefused extends Error {
  readonly retryable = false;
}

export type ImportEvent =
  /** A file is imported. Its tile is gone; plug follow-up work (thumbnails) in here. */
  | { type: "ready"; key: string; projectId: Id; asset: MediaAsset; batch: number }
  | { type: "failed"; key: string; projectId: Id; name: string; reason: string; batch: number }
  /** Every file of a batch has settled (retries count as their own batch of one). */
  | { type: "batch"; batch: number; projectId: Id; imported: MediaAsset[]; failed: { name: string; reason: string }[]; ms: number };

/** A counting semaphore: at most `max` runs at a time, started in call order. */
export class Limiter {
  private active = 0;
  private waiting: (() => void)[] = [];
  constructor(readonly max: number) {}

  get running(): number {
    return this.active;
  }

  get queued(): number {
    return this.waiting.length;
  }

  async run<T>(fn: () => Promise<T>): Promise<T> {
    if (this.active >= this.max) await new Promise<void>((res) => this.waiting.push(res));
    else this.active++;
    try {
      return await fn();
    } finally {
      const next = this.waiting.shift();
      // Hand the slot straight to the next waiter, so the count never dips.
      if (next) next();
      else this.active--;
    }
  }
}

/**
 * Default limits. Browser probing is light, so several run at once. Copies run
 * in the host, in parallel. The engine serves one request at a time over its
 * stdio pipe (McpClient queues calls in order), so more than one media_import
 * in flight adds no speed and only makes an edit wait behind the extra ones.
 */
export const LIMITS = {
  demo: { copying: 4, reading: 6 },
  engine: { copying: 3, reading: 1 },
} as const;

interface Job {
  tile: ImportTile;
  source: ImportSource;
}

interface Batch {
  projectId: Id;
  left: number;
  imported: MediaAsset[];
  failed: { name: string; reason: string }[];
  start: number;
}

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e)) || "Something went wrong.";

export class ImportQueue {
  private jobs = new Map<string, Job>();
  private order: string[] = [];
  private limiters: Record<ImportStep, Limiter>;
  private listeners = new Set<(e: ImportEvent) => void>();
  private changed = new Set<() => void>();
  private batches = new Map<number, Batch>();
  private nextKey = 0;
  private nextBatch = 0;
  private snapshot: ImportTile[] = [];

  constructor(
    private readonly importOne: ImportOne,
    limits: Record<ImportStep, number> = LIMITS.demo,
    private readonly clock: () => number = Date.now,
  ) {
    this.limiters = { copying: new Limiter(limits.copying), reading: new Limiter(limits.reading) };
  }

  /** Current tiles in queue order. The same array until something changes. */
  tiles(): ImportTile[] {
    return this.snapshot;
  }

  /** Called after any tile change (for the store to mirror). */
  onChange(fn: () => void): () => void {
    this.changed.add(fn);
    return () => this.changed.delete(fn);
  }

  /** Ready, failed and batch events. The hook for follow-up work such as thumbnails. */
  subscribe(fn: (e: ImportEvent) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** Add a tile per source now and start the work in the background. Returns the tile keys. */
  enqueue(projectId: Id, sources: ImportSource[]): string[] {
    if (sources.length === 0) return [];
    const t0 = now();
    const batch = ++this.nextBatch;
    const base = this.clock();
    this.batches.set(batch, { projectId, left: sources.length, imported: [], failed: [], start: t0 });
    const keys = sources.map((source, i) => {
      const key = `imp-${++this.nextKey}`;
      const tile: ImportTile = { key, projectId, name: source.name, stage: "queued", retryable: true, addedAt: base + i / 1000, batch, queuedAt: t0 };
      this.jobs.set(key, { tile, source });
      this.order.push(key);
      return key;
    });
    this.emitChange();
    record("import.tiles", t0, now(), `${sources.length} file${sources.length === 1 ? "" : "s"}`);
    for (const key of keys) void this.run(key);
    return keys;
  }

  /** Try a failed file again. It counts as a new batch of one. */
  retry(key: string): void {
    const job = this.jobs.get(key);
    if (!job || job.tile.stage !== "failed" || !job.tile.retryable) return;
    const batch = ++this.nextBatch;
    this.batches.set(batch, { projectId: job.tile.projectId, left: 1, imported: [], failed: [], start: now() });
    const { reason: _drop, ...rest } = job.tile;
    job.tile = { ...rest, stage: "queued", batch };
    this.emitChange();
    void this.run(key);
  }

  /** Remove a failed tile. */
  dismiss(key: string): void {
    const job = this.jobs.get(key);
    if (!job || job.tile.stage !== "failed") return;
    this.remove(key);
  }

  /** Drop the tiles of a project (failed ones; running ones finish on their own). */
  dismissFailed(projectId: Id): void {
    for (const key of [...this.order]) {
      const t = this.jobs.get(key)?.tile;
      if (t && t.projectId === projectId && t.stage === "failed") this.remove(key);
    }
  }

  private async run(key: string) {
    const job = this.jobs.get(key);
    if (!job) return;
    const { tile } = job;
    const detail = tile.name;
    const start = now();
    const step: StepRunner = async (stage, fn) => {
      const queued = now();
      return this.limiters[stage].run(async () => {
        const begun = now();
        if (begun - queued > 1) record(`import.wait.${stage}`, queued, begun, detail);
        this.update(key, { stage });
        try {
          return await fn();
        } finally {
          record(`import.${stage === "copying" ? "copy" : "read"}`, begun, now(), detail);
          // Between steps the file waits for the next step's slot.
          this.update(key, { stage: "queued" });
        }
      });
    };
    try {
      const got = await this.importOne(tile.projectId, job.source, step);
      const asset: MediaAsset = { ...got, addedAt: tile.addedAt };
      record("import.ready", start, now(), detail);
      const batch = job.tile.batch;
      // The asset lands first (listeners add its row), then the tile goes: no gap in between.
      this.emit({ type: "ready", key, projectId: tile.projectId, asset, batch });
      this.remove(key);
      this.settle(batch, { asset });
    } catch (e) {
      const reason = messageOf(e);
      const retryable = !(e instanceof ImportRefused);
      record("import.failed", start, now(), `${detail}: ${reason}`);
      const batch = job.tile.batch;
      this.update(key, { stage: "failed", reason, retryable });
      this.emit({ type: "failed", key, projectId: tile.projectId, name: tile.name, reason, batch });
      this.settle(batch, { failed: { name: tile.name, reason } });
    }
  }

  private settle(batch: number, r: { asset?: MediaAsset; failed?: { name: string; reason: string } }) {
    const b = this.batches.get(batch);
    if (!b) return;
    if (r.asset) b.imported.push(r.asset);
    if (r.failed) b.failed.push(r.failed);
    if (--b.left > 0) return;
    this.batches.delete(batch);
    const n = b.imported.length + b.failed.length;
    const ms = record("import.batch", b.start, now(), `${n} file${n === 1 ? "" : "s"}, ${b.failed.length} failed`);
    // In queue order, whatever order they finished in.
    b.imported.sort((x, y) => x.addedAt - y.addedAt);
    this.emit({ type: "batch", batch, projectId: b.projectId, imported: b.imported, failed: b.failed, ms });
  }

  private update(key: string, patch: Partial<ImportTile>) {
    const job = this.jobs.get(key);
    if (!job) return;
    job.tile = { ...job.tile, ...patch };
    if (patch.stage !== "failed") delete job.tile.reason;
    this.emitChange();
  }

  private remove(key: string) {
    if (!this.jobs.delete(key)) return;
    this.order = this.order.filter((k) => k !== key);
    this.emitChange();
  }

  private emitChange() {
    this.snapshot = this.order.map((k) => this.jobs.get(k)!.tile);
    for (const fn of this.changed) fn();
  }

  private emit(e: ImportEvent) {
    for (const fn of this.listeners) {
      try {
        fn(e);
      } catch (err) {
        console.error("Tomada: an import listener failed", err);
      }
    }
  }
}
