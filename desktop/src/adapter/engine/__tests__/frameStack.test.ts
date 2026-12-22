import { expect, it } from "vitest";
import { stackOf } from "../frameStack";

const L = (layer: string) => ({ layer });
const C = (clip: string) => ({ clip });

it("takes a frame apart from the lowest that moves, a picture for each unbroken run", () => {
  // Topmost first, as the engine lists them.
  const items = [L("top"), L("a"), L("b"), C("person"), L("c"), C("room")];
  expect(stackOf(items, ["a", "b", "c"])).toEqual([
    { moves: true, items: [L("c")] },
    { moves: false, items: [C("person")] },
    { moves: true, items: [L("b"), L("a")] },
    { moves: false, items: [L("top")] },
  ]);
  expect(stackOf(items, ["top"])).toEqual([{ moves: true, items: [L("top")] }]);
});

it("asks for no picture of nothing, and gives up where the parts wouldn't be right or are too many", () => {
  expect(stackOf([L("a"), C("room")], ["off-screen"])).toEqual([]);
  // A dissolve over or between what moves; one under it stays in the picture below.
  expect(stackOf([C("in"), C("out"), L("a")], ["a"], ["in", "out"])).toBeNull();
  expect(stackOf([L("a"), C("in"), C("out")], ["a"], ["in", "out"])).toHaveLength(1);
  const many = Array.from({ length: 10 }, (_, i) => L(`l${i}`));
  expect(stackOf(many, many.filter((_, i) => i % 2).map((l) => l.layer))).toBeNull();
});
