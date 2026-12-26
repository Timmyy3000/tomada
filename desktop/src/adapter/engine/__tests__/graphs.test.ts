import { expect, it } from "vitest";
import { groupsOf, isGraph } from "../../../domain/layers";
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
