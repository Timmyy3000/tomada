import { HEAD, MAGIC, SharedFrames, StreamFrames, layout, readHead, type LiveFrame, type LiveSource } from "../frames";
import { MadeUpEngine, headOf } from "../madeUp";

const frame = (request: number, n: number, more: Partial<LiveFrame> = {}): LiveFrame => ({ request, frame: n, revision: 1, width: 4, height: 4, part: 1, ready: 0, heard: 0, ...more });
const pixels = (f: LiveFrame) => new Uint8Array(f.width * f.height * 4).fill(f.frame);

/** What take shows, checked to have come with its own pixels. */
function shown(source: LiveSource): number | null {
  let got: number[] = [];
  const f = source.take((_, p) => (got = [...p]));
  if (f) expect(got).toEqual([...pixels(f)]);
  return f && f.frame;
}

test("a frame's head is laid out as the engine writes it", () => {
  // src/live.rs asserts these same bytes.
  const said = "02000000070000007800000029000000c00300001c0200000200000000000000000000000000f83f" + "0000000000000440" + "0".repeat(32);
  const bytes = Uint8Array.from(said.match(/../g)!, (h) => parseInt(h, 16));
  const head: LiveFrame = { request: 7, frame: 120, revision: 41, width: 960, height: 540, part: 2, ready: 1.5, heard: 2.5 };
  expect(readHead(new DataView(bytes.buffer))).toEqual(head);
  expect([...headOf(head, 2)]).toEqual([...bytes]);
  expect(String.fromCharCode(...headOf(head, MAGIC).subarray(0, 4))).toBe("TMLV");
});

test("a ring is divided as the engine divides it", () => {
  expect(layout(2560, 1440)).toEqual({ slots: 4, slotBytes: 14_745_664, bytes: 58_982_720 });
  expect(layout(1280, 720)).toEqual({ slots: 8, slotBytes: 3_686_464, bytes: 29_491_776 });
  expect(layout(5, 3)).toEqual({ slots: 8, slotBytes: 128, bytes: 1088 });
  expect(layout(3840, 2160)).toBeNull();
  expect(layout(0, 100)).toBeNull();
});

describe("shared memory", () => {
  function start() {
    const engine = new MadeUpEngine(4, 4);
    return { engine, source: new SharedFrames(engine.memory), put: (f: LiveFrame, finish = true) => engine.put(f, pixels(f), finish) };
  }

  test("the clock decides which frame shows, and late ones are passed over", () => {
    const { source, put } = start();
    source.ask(1, 0);
    for (const n of [0, 1, 2, 3]) put(frame(1, n));
    expect(shown(source)).toBe(0);
    expect(shown(source)).toBeNull();
    source.at(3);
    expect(shown(source)).toBe(3);
    // The frame for 5 is not there yet: 3 stays, and 6 is not shown early.
    put(frame(1, 6));
    source.at(5);
    expect(shown(source)).toBeNull();
  });

  test("only the newest request is shown", () => {
    const { source, put } = start();
    source.ask(1, 0);
    put(frame(1, 0));
    source.ask(2, 90);
    expect(shown(source)).toBeNull();
    put(frame(1, 1));
    expect(shown(source)).toBeNull();
    put(frame(2, 90));
    expect(shown(source)).toBe(90);
    // Back to a place that was on screen before.
    source.ask(3, 0);
    expect(shown(source)).toBeNull();
    put(frame(3, 0));
    expect(shown(source)).toBe(0);
  });

  test("a small frame gives way to the sharp one, not the other way round", () => {
    const { source, put } = start();
    source.ask(1, 9);
    put(frame(1, 9, { width: 2, height: 2, part: 2 }));
    expect(shown(source)).toBe(9);
    put(frame(1, 9));
    expect(shown(source)).toBe(9);
    put(frame(1, 9, { width: 2, height: 2, part: 2 }));
    expect(shown(source)).toBeNull();
  });

  test("a frame being written, or written over while it is read, is not shown", () => {
    const { engine, source, put } = start();
    source.ask(1, 0);
    put(frame(1, 0), false);
    expect(source.take(() => {})).toBeNull();
    put(frame(1, 0));
    const over = source.take(() => {
      const ints = new Int32Array(engine.memory);
      const slot = HEAD / 4 + layout(4, 4)!.slotBytes / 4;
      ints[slot] = ints[slot]! + 2;
    });
    expect(over).toBeNull();
    // Whole again: it is shown.
    expect(shown(source)).toBe(0);
  });

  test("a frame still to come is kept, and the picture can be taken again after it is lost", () => {
    const { source, put } = start();
    source.ask(1, 0);
    for (let n = 0; n < 8; n++) expect(put(frame(1, n))).toBe(true);
    expect(put(frame(1, 8))).toBe(false);
    expect(shown(source)).toBe(0);
    source.forget();
    expect(shown(source)).toBe(0);
    source.at(1);
    expect(put(frame(1, 8))).toBe(true);
  });

  test("memory that holds no ring shows nothing", () => {
    const source = new SharedFrames(new ArrayBuffer(4096));
    source.ask(1, 0);
    expect(source.take(() => {})).toBeNull();
  });
});

describe("a local connection", () => {
  function start() {
    const clock: number[] = [];
    const source = new StreamFrames((n) => clock.push(n));
    let to!: ReadableStreamDefaultController<Uint8Array>;
    const done = source.read(new ReadableStream<Uint8Array>({ start: (c) => void (to = c) }));
    // The test decides when a failure is looked at.
    done.catch(() => {});
    const send = (f: LiveFrame) => [headOf(f, MAGIC), pixels(f)].forEach((b) => to.enqueue(b));
    const settle = () => new Promise((go) => setTimeout(go, 0));
    return { clock, source, send, settle, done, to: () => to };
  }

  test("frames come in pieces of any size and show by the clock", async () => {
    const { clock, source, to, settle, done } = start();
    source.ask(1, 0);
    const all = [0, 1, 2].flatMap((n) => [...headOf(frame(1, n), MAGIC), ...pixels(frame(1, n))]);
    for (let i = 0; i < all.length; i += 37) to().enqueue(Uint8Array.from(all.slice(i, i + 37)));
    to().close();
    await done;
    await settle();
    expect(shown(source)).toBe(0);
    source.at(2);
    expect(shown(source)).toBe(2);
    expect(clock).toEqual([0, 2]);
  });

  test("the reader waits when enough frames do, and goes on when the clock moves or something else is asked", async () => {
    const { source, send, settle } = start();
    source.ask(1, 0);
    for (let n = 0; n < 12; n++) send(frame(1, n));
    await settle();
    source.at(11);
    expect(shown(source)).toBe(7);
    await settle();
    expect(shown(source)).toBe(11);
    source.ask(2, 50);
    send(frame(1, 12));
    send(frame(2, 50));
    await settle();
    expect(shown(source)).toBe(50);
  });

  test("what is not a frame, or half of one, ends it", async () => {
    const wrong = start();
    wrong.to().enqueue(new Uint8Array(HEAD));
    await expect(wrong.done).rejects.toThrow("something else");
    const half = start();
    half.to().enqueue(headOf(frame(1, 0), MAGIC));
    half.to().close();
    await expect(half.done).rejects.toThrow("inside a frame");
  });
});
