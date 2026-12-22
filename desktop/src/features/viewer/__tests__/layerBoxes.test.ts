import { expect, it, vi } from "vitest";
import { LayerBoxes, type Box } from "../layerBoxes";

const B: Box = { x0: 0, y0: 0, x1: 1, y1: 1 };
const tick = () => new Promise((r) => setTimeout(r));
/** An engine that answers when told to. */
function engine(all?: string[]) {
  const waiting: (() => void)[] = [];
  const ask = vi.fn((id: string, _frame: number) => new Promise<ReadonlyMap<string, Box | null>>((r) => waiting.push(() => r(new Map((all ?? [id]).map((x) => [x, B]))))));
  return { ask, answer: async () => (waiting.shift()!(), await tick()), asked: () => ask.mock.calls.map((c) => c.join("@")) };
}

it("asks one thing at a time, clicks first, and keeps the answers", async () => {
  const e = engine();
  const boxes = new LayerBoxes(e.ask);
  boxes.at(1, "layers");
  for (const id of ["a", "b", "c"]) void boxes.box(id);
  const click = boxes.box("c", true);
  void boxes.box("d", true);
  expect(e.asked()).toEqual(["a@1"]);
  await e.answer();
  await e.answer();
  expect(await click).toEqual(B);
  expect(e.asked()).toEqual(["a@1", "c@1", "d@1"]);
  await e.answer();
  await e.answer();
  expect(await boxes.box("a")).toEqual(B);
  expect(e.ask).toHaveBeenCalledTimes(4);
});

it("drops what waits for a frame that has gone by", async () => {
  const e = engine();
  const boxes = new LayerBoxes(e.ask);
  const old = [];
  for (let f = 0; f < 40; f++) {
    boxes.at(f, "layers");
    old.push(boxes.box("a"));
  }
  await e.answer();
  await e.answer();
  expect(e.asked()).toEqual(["a@0", "a@39"]);
  expect(await old[5]).toBeUndefined();
  expect(await old[39]).toEqual(B);
});

it("takes every box an engine gives in one answer", async () => {
  const e = engine(["a", "b"]);
  const boxes = new LayerBoxes(e.ask);
  boxes.at(1, "layers");
  const both = Promise.all([boxes.box("a"), boxes.box("b")]);
  await e.answer();
  expect(await both).toEqual([B, B]);
  expect(e.ask).toHaveBeenCalledTimes(1);
});
