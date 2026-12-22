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
}

/** Stills kept, each in a file of its own that is written over in turn: stepping back shows one at once. */
const STILLS = 8;

/**
 * The preview engine's work, one job at a time: the frame at a paused playhead first, then the stretches from the
 * playhead on. A new frame stops the stretch being drawn (its finished frames stay in the engine's cache); a frame
 * being drawn is let finish, and only the latest one asked for meanwhile is drawn next.
 */
export class PictureQueue {
  /** URLs by key. Insertion order: the last still is the last one drawn. */
  readonly stills = new Map<string, string>();
  readonly ready = new Map<string, string>();
  /** Keys that failed, with why: not tried again until the project changes or Play is pressed. */
  readonly failed = new Map<string, string>();
  private work: PictureWork | null = null;
  private running: { key: string; still: boolean; stop: AbortController } | null = null;
  private drawn = 0;
  /** Paused frames' files are this window's own; stretches' are shared. */
  private readonly mine = Math.random().toString(36).slice(2, 8);

  constructor(private readonly changed: () => void) {}

  set(work: PictureWork | null): void {
    if (work?.engine !== this.work?.engine) this.failed.clear();
    this.work = work;
    const now = this.running;
    if (now && !now.still && (!work || this.nextStill() || !work.stretches.some((s) => s.key === now.key))) now.stop.abort();
    void this.run();
  }

  retry(): void {
    this.failed.clear();
    void this.run();
  }

  /** Another project: the last frame drawn for this one may not stand in there. Stretches are named by what they show. */
  clear(): void {
    this.set(null);
    this.stills.clear();
  }

  private nextStill() {
    const s = this.work?.still;
    return s && !this.stills.has(s.key) && !this.failed.has(s.key) ? s : null;
  }

  private nextStretch(): Stretch | null {
    const w = this.work;
    const left = w?.stretches.filter((s) => !this.ready.has(s.key) && !this.failed.has(s.key)) ?? [];
    return left.find((s) => s.to > w!.playhead) ?? left[0] ?? null;
  }

  private async run(): Promise<void> {
    if (this.running) return;
    const still = this.nextStill();
    const stretch = still ? null : this.nextStretch();
    const job = still ?? stretch;
    if (!job) return;
    const { engine } = this.work!;
    const stop = new AbortController();
    this.running = { key: job.key, still: !!still, stop };
    try {
      if (still) {
        const url = `${await engine.frame(still.frame, `frame-${this.mine}-${this.drawn++ % STILLS}`, stop.signal)}?${still.key}`;
        await decoded(url);
        this.stills.set(still.key, url);
        if (this.stills.size > STILLS) this.stills.delete(this.stills.keys().next().value!);
      } else this.ready.set(job.key, await engine.stretch(stretch!.from, stretch!.to, `part-${job.key}`, stop.signal));
    } catch (e) {
      if (!stop.signal.aborted) {
        this.failed.set(job.key, e instanceof Error ? e.message : String(e));
        trace("pictureFailed", null, { key: job.key, message: String(e) });
      }
    } finally {
      this.running = null;
    }
    this.changed();
    void this.run();
  }
}

/** Load a picture before it is shown, so the one on screen is replaced in one paint. */
async function decoded(url: string): Promise<void> {
  if (typeof Image === "undefined" || !Image.prototype.decode) return;
  const img = new Image();
  img.src = url;
  await img.decode();
}
