import type { EnginePicture } from "../../adapter/engine/engineClient";
import { trace } from "./trace";

/** A stretch of the timeline the engine draws ahead as a video, named by what it shows. */
export interface Stretch {
  from: number;
  to: number;
  key: string;
}

/** What the viewer wants drawn now. */
export interface PictureWork {
  engine: EnginePicture;
  /** The paused playhead's frame, or null while playing. */
  still: { frame: number; key: string } | null;
  /** Every stretch only the engine can draw. */
  stretches: Stretch[];
  playhead: number;
  /** Frames after the playhead whose stretches are drawn at once. The rest wait until the user is idle. */
  ahead: number;
  idle: boolean;
  /** No stretch is drawn while an export runs: it needs the graphics card and the disk more. */
  exporting: boolean;
}

/** Why a picture couldn't be drawn, with the engine's error code when it has one. */
export interface Failure {
  message: string;
  code?: string;
}

/** Stills kept, each in a file of its own that is written over in turn: stepping back shows one at once. */
const STILLS = 8;
export const NO_ROOM = "There isn't enough free disk space for it.";

/**
 * The preview engine's work, one job at a time: the frame at a paused playhead first, then the stretches just ahead of
 * it, and the rest of the film only while the user is idle. A new frame, or work that is no longer wanted, stops the
 * stretch being drawn (its finished frames stay in the engine's cache), but not one the playhead has only just left:
 * playing the same seconds again and again would never get them ready. A frame being drawn is let finish, and only the
 * latest one asked for meanwhile is drawn next.
 */
export class PictureQueue {
  /** URLs by key. Insertion order: the last still is the last one drawn. */
  readonly stills = new Map<string, string>();
  readonly ready = new Map<string, string>();
  /** Keys that failed, with why: not tried again until the project changes or Play is pressed. */
  readonly failed = new Map<string, Failure>();
  private work: PictureWork | null = null;
  private running: { key: string; still: boolean; stop: AbortController } | null = null;
  /** The file number each kept still is in. */
  private readonly slots = new Map<string, number>();
  /** Paused frames' files are this window's own; stretches' are shared. */
  private readonly mine = Math.random().toString(36).slice(2, 8);
  /** The project states whose stretches on disk were taken up, whose leftovers were deleted, and that filled the disk's share. */
  private known: EnginePicture | null = null;
  private pruned: EnginePicture | null = null;
  private full: EnginePicture | null = null;

  constructor(private readonly changed: () => void) {}

  set(work: PictureWork | null): void {
    if (work?.engine !== this.work?.engine) this.failed.clear();
    this.work = work;
    const now = this.running;
    if (now && !now.still && (this.nextStill() || !work?.stretches.some((s) => s.key === now.key && (this.wanted(s) || this.justLeft(s))))) now.stop.abort();
    void this.run();
  }

  retry(): void {
    this.failed.clear();
    this.full = null;
    void this.run();
  }

  /** Another project: nothing drawn for this one may stand in there. Coming back finds its stretches on disk. */
  clear(): void {
    this.set(null);
    this.stills.clear();
    this.slots.clear();
    this.ready.clear();
  }

  private nextStill() {
    const s = this.work?.still;
    return s && !this.stills.has(s.key) && !this.failed.has(s.key) ? s : null;
  }

  private near(s: Stretch): boolean {
    const w = this.work!;
    return s.to > w.playhead && s.from < w.playhead + w.ahead;
  }
  private wanted(s: Stretch): boolean {
    const w = this.work!;
    return !w.exporting && (this.near(s) || w.idle);
  }

  private justLeft(s: Stretch): boolean {
    const w = this.work!;
    return !w.exporting && s.to <= w.playhead && w.playhead - s.to < s.to - s.from;
  }

  private nextStretch(): Stretch | null {
    const w = this.work;
    const left = w?.stretches.filter((s) => !this.ready.has(s.key) && !this.failed.has(s.key) && this.wanted(s)) ?? [];
    return left.find((s) => s.to > w!.playhead) ?? left[0] ?? null;
  }

  private async run(): Promise<void> {
    if (this.running || !this.work) return;
    const job = this.nextJob();
    if (!job) return;
    const stop = new AbortController();
    this.running = { key: job.key, still: job.still, stop };
    try {
      await job.run(stop.signal);
    } catch (e) {
      if (!stop.signal.aborted) {
        const code = (e as { code?: unknown } | null)?.code;
        this.failed.set(job.key, { message: e instanceof Error ? e.message : String(e), ...(typeof code === "string" ? { code } : {}) });
        trace("pictureFailed", null, { key: job.key, message: String(e) });
      }
    } finally {
      this.running = null;
    }
    this.changed();
    void this.run();
  }

  private nextJob(): { key: string; still: boolean; run: (signal: AbortSignal) => Promise<void> } | null {
    const w = this.work!;
    const { engine } = w;
    const still = this.nextStill();
    if (still) return { key: still.key, still: true, run: (signal) => this.drawStill(engine, still, signal) };
    // Housekeeping is let finish, like a still. Each is done once for a state of the project, whether or not it works.
    if (this.known !== engine) {
      this.known = engine;
      return { key: "known", still: true, run: async () => (await engine.drawn(w.stretches.map((s) => s.key))).forEach((url, key) => this.work?.engine === engine && this.ready.set(key, url)) };
    }
    const stretch = this.nextStretch();
    if (w.idle && this.pruned !== engine && !(stretch && this.near(stretch))) {
      this.pruned = engine;
      const plan = w.stretches.map((s) => s.key);
      for (const key of this.ready.keys()) if (!plan.includes(key)) this.ready.delete(key);
      return { key: "prune", still: true, run: () => engine.prune(plan) };
    }
    if (!stretch || (this.full === engine && !this.near(stretch))) return null;
    return { key: stretch.key, still: false, run: (signal) => this.drawStretch(w, stretch, signal) };
  }

  private async drawStill(engine: EnginePicture, still: { frame: number; key: string }, signal: AbortSignal): Promise<void> {
    if (this.stills.size >= STILLS) {
      const oldest = this.stills.keys().next().value!;
      this.stills.delete(oldest);
      this.slots.delete(oldest);
    }
    // One no kept still is in: a draw that failed may have left any of the others free.
    const used = new Set(this.slots.values());
    const slot = Array.from({ length: STILLS }, (_, i) => i).find((i) => !used.has(i))!;
    const url = `${await engine.frame(still.frame, `frame-${this.mine}-${slot}`, signal)}?${still.key}`;
    await decoded(url);
    this.stills.set(still.key, url);
    this.slots.set(still.key, slot);
  }

  private async drawStretch(w: PictureWork, stretch: Stretch, signal: AbortSignal): Promise<void> {
    const near = this.near(stretch);
    // Just ahead of the playhead, a stretch may take the place of those farthest from it. Drawn while idle, never:
    // a film too long for its share of the disk would push out its own stretches for ever.
    const far = (s: Stretch) => Math.abs(s.from - w.playhead);
    const last = near ? w.stretches.filter((s) => this.ready.has(s.key) && !this.near(s)).sort((a, b) => far(b) - far(a)).map((s) => s.key) : [];
    const { removed, fits } = await w.engine.room(w.stretches.map((s) => s.key), last);
    for (const key of removed) this.ready.delete(key);
    if (!fits) {
      if (near) throw new Error(NO_ROOM);
      this.full = w.engine;
      return;
    }
    if (signal.aborted) return;
    this.ready.set(stretch.key, await w.engine.stretch(stretch.from, stretch.to, stretch.key, signal));
  }
}

/** Load a picture before it is shown, so the one on screen is replaced in one paint. */
async function decoded(url: string): Promise<void> {
  if (typeof Image === "undefined" || !Image.prototype.decode) return;
  const img = new Image();
  img.src = url;
  await img.decode();
}
