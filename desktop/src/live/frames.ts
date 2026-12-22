/**
 * The page's end of the live preview's channel: frames the engine draws, taken from memory shared with it (Windows)
 * or from a local connection. The engine's end is src/live.rs; docs/live-preview.md describes both.
 */

/** "TMLV" */
export const MAGIC = 0x564c4d54;
export const VERSION = 1;
/** Bytes before the first slot, and before the pixels of each frame. */
export const HEAD = 64;
/** The most memory the waiting frames may take. */
export const MOST_BYTES = 64 * 1024 * 1024;
const MOST_SLOTS = 8;
const LEAST_SLOTS = 3;
const AT = 6;

export interface LiveFrame {
  /** The number of the request it answers. */
  request: number;
  /** Its number in the film. */
  frame: number;
  /** The project's revision it was drawn from. */
  revision: number;
  width: number;
  height: number;
  /** 1: sharp. More: a first look at the same frame, softer or smaller; the sharp one follows. */
  part: number;
  /** When the engine had it ready, in milliseconds since 1970. */
  ready: number;
  /** When the engine heard of the request, likewise. With `ready` and the page's own clock this says where the time of a jump goes. */
  heard: number;
}

/** Where the viewer takes its frames from, whichever way they come. */
export interface LiveSource {
  /** The newest request, and the frame its clock starts at. Call it before the engine is asked. */
  ask(request: number, at: number): void;
  /** The frame the clock is at, by the sound. */
  at(frame: number): void;
  /**
   * The frame to show now, or null when the picture on screen stays: nothing newer that answers the newest request
   * and is not ahead of the clock. `upload` gets its pixels (RGBA, top row first), which are good only during the
   * call. Show what was uploaded only if a frame is returned: null after an upload means it changed meanwhile.
   */
  take(upload: (frame: LiveFrame, pixels: Uint8Array) => void): LiveFrame | null;
  /** The picture was lost (a lost WebGL context): take the same frame again. */
  forget(): void;
}

export interface Layout {
  slots: number;
  slotBytes: number;
  bytes: number;
}

/** The ring for frames up to a size, as the engine lays it. Null when they are too large. */
export function layout(width: number, height: number): Layout | null {
  const pixels = width * height * 4;
  if (!Number.isSafeInteger(pixels) || pixels <= 0) return null;
  const slotBytes = Math.ceil(pixels / HEAD) * HEAD + HEAD;
  const slots = Math.min(MOST_SLOTS, Math.floor((MOST_BYTES - HEAD) / slotBytes));
  return slots < LEAST_SLOTS ? null : { slots, slotBytes, bytes: HEAD + slots * slotBytes };
}

export function readHead(view: DataView, at = 0): LiveFrame {
  const int = (i: number) => view.getInt32(at + i * 4, true);
  return { request: int(1), frame: int(2), revision: int(3), width: int(4), height: int(5), part: int(6), ready: view.getFloat64(at + 32, true), heard: view.getFloat64(at + 40, true) };
}

/** Whether `a` should be shown rather than `b`: later in the film, or the same frame sharper. */
const better = (a: LiveFrame, b: LiveFrame | null) => !b || a.frame > b.frame || (a.frame === b.frame && a.part < b.part);

/** What both sources share: the newest request, its clock and what is on screen of it. */
class Shown {
  request = 0;
  clock = 0;
  last: LiveFrame | null = null;

  ask(request: number, at: number) {
    this.request = request;
    this.clock = at;
    this.last = null;
  }

  wants(f: LiveFrame): boolean {
    return f.request === this.request && f.frame <= this.clock && better(f, this.last);
  }
}

/** Frames in memory shared with the engine. */
export class SharedFrames implements LiveSource {
  private readonly ints: Int32Array;
  private readonly view: DataView;
  private readonly shown = new Shown();

  constructor(private readonly memory: ArrayBuffer) {
    this.ints = new Int32Array(memory, 0, Math.floor(memory.byteLength / 4));
    this.view = new DataView(memory);
  }

  /** False until the engine has laid the ring out. */
  private laid(): Layout | null {
    const int = (i: number) => Atomics.load(this.ints, i);
    if (int(0) !== MAGIC || int(1) !== VERSION) return null;
    const [slots, slotBytes] = [int(2), int(3)];
    const bytes = HEAD + slots * slotBytes;
    return slots > 0 && slotBytes > HEAD && bytes <= this.memory.byteLength ? { slots, slotBytes, bytes } : null;
  }

  ask(request: number, at: number) {
    this.shown.ask(request, at);
    Atomics.store(this.ints, AT, at);
  }

  at(frame: number) {
    this.shown.clock = frame;
    Atomics.store(this.ints, AT, frame);
  }

  forget() {
    this.shown.last = null;
  }

  take(upload: (frame: LiveFrame, pixels: Uint8Array) => void): LiveFrame | null {
    const ring = this.laid();
    if (!ring) return null;
    let best: { frame: LiveFrame; from: number; mark: number } | null = null;
    for (let s = 0; s < ring.slots; s++) {
      const from = HEAD + s * ring.slotBytes;
      const mark = Atomics.load(this.ints, from / 4);
      if (mark === 0 || mark % 2 !== 0) continue;
      const frame = readHead(this.view, from);
      // The head is whole only if its mark still stands after it was read.
      if (Atomics.load(this.ints, from / 4) !== mark || !this.shown.wants(frame)) continue;
      if (better(frame, best?.frame ?? null)) best = { frame, from, mark };
    }
    if (!best) return null;
    const { frame, from, mark } = best;
    const bytes = frame.width * frame.height * 4;
    if (bytes <= 0 || bytes > ring.slotBytes - HEAD) return null;
    upload(frame, new Uint8Array(this.memory, from + HEAD, bytes));
    if (Atomics.load(this.ints, from / 4) !== mark) return null;
    this.shown.last = frame;
    return frame;
  }
}

/** Frames from a local connection: the body of `fetch(stream)`. The reader waits while enough of them do. */
export class StreamFrames implements LiveSource {
  private readonly shown = new Shown();
  private waiting: { frame: LiveFrame; pixels: Uint8Array }[] = [];
  private room: (() => void) | null = null;

  /** `clock` tells the engine where the clock is (`at`), which shared memory does by itself. */
  constructor(private readonly clock: (frame: number) => void) {}

  ask(request: number, at: number) {
    this.shown.ask(request, at);
    this.clock(at);
    this.clear();
  }

  at(frame: number) {
    if (frame === this.shown.clock) return;
    this.shown.clock = frame;
    this.clock(frame);
    this.clear();
  }

  forget() {
    this.shown.last = null;
  }

  take(upload: (frame: LiveFrame, pixels: Uint8Array) => void): LiveFrame | null {
    let best: { frame: LiveFrame; pixels: Uint8Array } | null = null;
    for (const w of this.waiting) if (this.shown.wants(w.frame) && better(w.frame, best?.frame ?? null)) best = w;
    if (!best) return null;
    upload(best.frame, best.pixels);
    this.shown.last = best.frame;
    this.clear();
    return best.frame;
  }

  /** Drop what will not be shown again. The frame on screen stays, in case the picture is lost. */
  private clear() {
    const { request, clock, last } = this.shown;
    const newest = Math.max(last?.frame ?? -1, ...this.waiting.filter((w) => w.frame.request === request && w.frame.frame <= clock).map((w) => w.frame.frame));
    this.waiting = this.waiting.filter((w) => w.frame.request === request && w.frame.frame >= newest);
    this.room?.();
    this.room = null;
  }

  /** Read frames until the connection ends. Throws when what comes is not frames. */
  async read(body: ReadableStream<Uint8Array>): Promise<void> {
    const reader = body.getReader();
    let left: Uint8Array = new Uint8Array(0);
    const fill = async (into: Uint8Array): Promise<boolean> => {
      let n = 0;
      while (n < into.length) {
        if (!left.length) {
          const next = await reader.read();
          if (next.done) {
            if (n) throw new Error("the live preview's connection ended inside a frame");
            return false;
          }
          left = next.value;
        }
        const part = left.subarray(0, into.length - n);
        into.set(part, n);
        n += part.length;
        left = left.subarray(part.length);
      }
      return true;
    };
    try {
      const head = new Uint8Array(HEAD);
      const view = new DataView(head.buffer);
      while (await fill(head)) {
        const frame = readHead(view);
        const ring = layout(frame.width, frame.height);
        if (view.getInt32(0, true) !== MAGIC || !ring) throw new Error("the live preview's connection sent something else than a frame");
        const pixels = new Uint8Array(frame.width * frame.height * 4);
        if (!(await fill(pixels))) throw new Error("the live preview's connection ended inside a frame");
        // One of an older request is dropped here; one too many waits.
        while (frame.request === this.shown.request && this.waiting.length >= ring.slots) await new Promise<void>((go) => (this.room = go));
        if (frame.request >= this.shown.request) this.waiting.push({ frame, pixels });
      }
    } finally {
      await reader.cancel().catch(() => {});
    }
  }
}
