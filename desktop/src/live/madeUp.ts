import { HEAD, MAGIC, VERSION, layout, type LiveFrame } from "./frames";

/** Stands in for the engine in the sample page and in tests: writes a ring as src/live.rs does. */
export class MadeUpEngine {
  readonly memory: ArrayBuffer;
  private readonly ints: Int32Array;
  private readonly slots: { count: number; request: number; frame: number }[];
  private count = 0;

  constructor(
    width: number,
    height: number,
    private readonly ring = layout(width, height),
  ) {
    if (!ring) throw new Error("too large");
    this.memory = new ArrayBuffer(ring.bytes);
    this.ints = new Int32Array(this.memory);
    this.slots = Array.from({ length: ring.slots }, () => ({ count: 0, request: 0, frame: 0 }));
    this.ints.set([MAGIC, VERSION, ring.slots, ring.slotBytes, width, height]);
  }

  /** Write a frame, or only begin to. False when every slot holds one still to come. */
  put(f: LiveFrame, pixels: Uint8Array, finish = true): boolean {
    const at = Atomics.load(this.ints, 6);
    const free = this.slots.filter((s) => !s.count || s.request !== f.request || s.frame < at).sort((a, b) => a.count - b.count)[0];
    if (!free) return false;
    const from = HEAD + this.slots.indexOf(free) * this.ring!.slotBytes;
    const mark = Atomics.load(this.ints, from / 4) | 1;
    Atomics.store(this.ints, from / 4, mark);
    new Uint8Array(this.memory).set(headOf(f, mark), from);
    new Uint8Array(this.memory).set(pixels, from + HEAD);
    if (finish) Atomics.store(this.ints, from / 4, mark + 1);
    Object.assign(free, { count: ++this.count, request: f.request, frame: f.frame });
    return true;
  }
}

/** The 64 bytes before a frame's pixels. */
export function headOf(f: LiveFrame, mark: number): Uint8Array {
  const view = new DataView(new ArrayBuffer(HEAD));
  [mark, f.request, f.frame, f.revision, f.width, f.height, f.part].forEach((v, i) => view.setInt32(i * 4, v, true));
  view.setFloat64(32, f.ready, true);
  view.setFloat64(40, f.heard, true);
  return new Uint8Array(view.buffer);
}
