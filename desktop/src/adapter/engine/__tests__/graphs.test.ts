import { expect, it } from "vitest";
import { changesTo, placeOf } from "../../../domain/layerEdits";
import { graphPlace, groupsOf, isGraph } from "../../../domain/layers";
import { layersOf } from "../mapping";
import type { EngineGraph } from "../wire";

const FPS = { n: 30n, d: 1n };
const at = { x: 0, y: 0, start: "2", duration: "10", group: "wave" };
const drawn = (id: string) => ({ id, kind: "vector", svg: "f", ...at });
const text = (id: string, words: string, x = 0, y = 0) => ({ id, kind: "text", text: words, size_px: 32, color: "#ffffff", ...at, x, y });
const wave = [drawn("wave-axes"), text("wave-x0", "0", 0, 900), text("wave-x1", "π", 200, 900), text("wave-y0", "1.0", 0, 300), drawn("wave-curve"), text("wave-formula", "y = sin(x)", 500, 100), drawn("wave-point"), text("wave-value", "y = 0.00", 600, 500)];
const listed: EngineGraph = { group: "wave", y: "sin(x)", axes: "wave-axes", curves: ["wave-curve"], points: ["wave-point"], values: ["wave-value"], formulas: ["wave-formula"], numbers: ["wave-x0", "wave-x1", "wave-y0"] };
const barOf = (raw: object[], graphs?: EngineGraph[]) => groupsOf(layersOf(raw, FPS, 900, [{ path: "wave" }], graphs), 30)[0]!;
const names = (raw: object[], graphs?: EngineGraph[]) => barOf(raw, graphs).items!.map((b) => b.label);
/** As the engine lists it once some layers are gone. */
const without = (...gone: string[]): [object[], EngineGraph[]] => {
  const left = (ids: string[] = []) => ids.filter((id) => !gone.includes(id));
  return [wave.filter((l) => !gone.includes(l.id)), [{ ...listed, curves: left(listed.curves), points: left(listed.points), numbers: left(listed.numbers) }]];
};

it("shows a graph by what is in it, with its numbers as one", () => {
  const bar = barOf(wave, [listed]);
  expect([bar.label, bar.group, isGraph(bar.layers), bar.layers.length]).toEqual(["wave", "wave", true, 8]);
  expect(names(wave, [listed]).sort()).toEqual(["Axes", "Curve", "Numbers", "Point", "y = 0.00", "y = sin(x)"]);
  expect(bar.items!.find((b) => b.label === "Numbers")!.items!.map((b) => b.label).sort()).toEqual(["0", "1.0", "π"]);
  // Every layer can still be selected.
  expect(bar.items!.flatMap((b) => b.layers)).toHaveLength(8);
});

it("goes by the engine's word alone: the same names in a person's group say nothing", () => {
  expect(isGraph(barOf(wave).layers)).toBe(false);
  expect(names(wave)).toContain("Wave curve");
  expect(names(wave, [])).toHaveLength(8);
  // Of a shape this version doesn't know.
  for (const odd of [null, [null], [{ curves: "wave-curve" }], {}]) expect(() => barOf(wave, odd as never)).not.toThrow();
});

it("looks right with several curves, without its numbers, and with something of a person's in it", () => {
  const two: [object[], EngineGraph[]] = [[...wave, drawn("wave-curve2"), drawn("arrow")], [{ ...listed, curves: ["wave-curve", "wave-curve2"] }]];
  expect(names(...two)).toEqual(expect.arrayContaining(["Curve 1", "Curve 2", "Arrow", "Numbers", "Point"]));
  expect(names(...without("wave-x0", "wave-x1", "wave-y0")).sort()).toEqual(["Axes", "Curve", "Point", "y = 0.00", "y = sin(x)"]);
  expect(names(...without("wave-x0", "wave-x1"))).toContain("1.0");
  // Without its curve it is none any more.
  expect(isGraph(barOf(wave.filter((l) => l.id !== "wave-curve"), []).layers)).toBe(false);
});

it("lies where the engine says, and goes from there to what is typed", () => {
  const frame = { x: 268.8, y: 259.2, width: 1344, height: 626.4 };
  const bar = barOf(wave, [{ ...listed, frame }]);
  expect(placeOf(bar)).toEqual({ x: 268.8, y: 259.2 });
  const to = changesTo(bar, { do: "place", x: 300 });
  expect(to).toHaveLength(8);
  expect(to.find((c) => c.id === "wave-formula")!.patch.x).toBeCloseTo(500 + 31.2, 6);
  // Moved, with its place still drawn inside the curve.
  const moved = wave.map((l) => ({ ...l, x: l.x + 40 }));
  expect(placeOf(barOf(moved, [{ ...listed, frame: { ...frame, x: 308.8 } }])).x).toBeCloseTo(308.8, 6);
  // Without one place of its own there is none to tell.
  expect(graphPlace(barOf(wave, [listed]).layers)).toBeUndefined();
  expect(graphPlace(barOf(wave, [{ ...listed, frame: { x: null, y: 1 } } as never]).layers)).toBeUndefined();
});

it("is a graph as a whole, and not its curve alone or a group around it", () => {
  const bar = barOf(wave, [listed]);
  expect(bar.items!.map((b) => isGraph(b.layers))).not.toContain(true);
  const card = [...wave.map((l) => ({ ...l, group: "Card/wave" })), { ...text("title", "Waves"), group: "Card" }];
  const around = groupsOf(layersOf(card, FPS, 900, [{ path: "Card" }, { path: "Card/wave" }], [{ ...listed, group: "Card/wave" }]), 30)[0]!;
  expect([around.label, isGraph(around.layers)]).toEqual(["Card", false]);
  expect(around.items!.map((b) => [b.label, isGraph(b.layers)])).toEqual(expect.arrayContaining([["wave", true], ["Waves", false]]));
});
