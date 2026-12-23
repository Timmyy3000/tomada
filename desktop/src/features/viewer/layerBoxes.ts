import type { Frames, Id } from "../../domain/types";

export interface Box {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
  /** One layer's: the point it turns about, where it rests. */
  mid?: { x: number; y: number };
}

/** The boxes the engine gives for an ask about one layer: that one's, or every layer's of the frame, whichever it can. */
export type AskBoxes = (id: Id, frame: Frames) => Promise<ReadonlyMap<Id, Box | null>>;

interface Job {
  id: Id;
  urgent: boolean;
  done: (box: Box | null | undefined) => void;
  box: Promise<Box | null | undefined>;
}

/**
 * Where layers are in the frame shown. The engine is asked one thing at a time, clicks before what is only being
 * prepared, and never about a frame that has gone by: what waits for one is dropped. Answers are kept while the frame
 * and the layers stay.
 */
export class LayerBoxes {
  private scope: readonly unknown[] = [];
  private frame: Frames = 0;
  private known = new Map<Id, Box | null>();
  private jobs: Job[] = [];
  private busy = false;

  constructor(private readonly ask: AskBoxes) {}

  /** What the boxes are for now. */
  at(frame: Frames, layers: unknown): void {
    if (this.scope[0] === frame && this.scope[1] === layers) return;
    this.scope = [frame, layers];
    this.frame = frame;
    this.known = new Map();
    for (const j of this.jobs.splice(0)) j.done(undefined);
  }

  /** A layer's box, null when it draws nothing here. Undefined: the frame changed before it was known. */
  box(id: Id, urgent = false): Promise<Box | null | undefined> {
    const had = this.known.get(id);
    if (had !== undefined) return Promise.resolve(had);
    let job = this.jobs.find((j) => j.id === id);
    if (job) {
      if (urgent && !job.urgent) {
        this.jobs.splice(this.jobs.indexOf(job), 1);
        job.urgent = true;
        this.enter(job);
      }
    } else {
      let done!: Job["done"];
      const box = new Promise<Box | null | undefined>((r) => (done = r));
      job = { id, urgent, done, box };
      this.enter(job);
      void this.pump();
    }
    return job.box;
  }

  /** The point a layer turns about, when its box is known. */
  middle(id: Id): { x: number; y: number } | undefined {
    return this.known.get(id)?.mid;
  }

  /** The boxes known now, but those of `without`: what a drag can line up with. */
  others(without: readonly Id[]): Box[] {
    return [...this.known].flatMap(([id, b]) => (b && !without.includes(id) ? [b] : []));
  }

  private enter(job: Job): void {
    const at = job.urgent ? this.jobs.findIndex((j) => !j.urgent) : -1;
    if (at < 0) this.jobs.push(job);
    else this.jobs.splice(at, 0, job);
  }

  private async pump(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    for (let job = this.jobs[0]; job; job = this.jobs[0]) {
      const scope = this.scope;
      const said = await this.ask(job.id, this.frame).catch(() => new Map<Id, Box | null>());
      if (scope !== this.scope) continue; // its frame has gone, and its job with it
      this.known.set(job.id, null);
      for (const [id, box] of said) this.known.set(id, box);
      const answered = this.jobs.filter((j) => this.known.has(j.id));
      this.jobs = this.jobs.filter((j) => !answered.includes(j));
      for (const j of answered) j.done(this.known.get(j.id));
    }
    this.busy = false;
  }
}
