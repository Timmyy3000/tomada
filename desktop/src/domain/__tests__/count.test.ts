import { expect, it } from "vitest";
import { around, atRest, readNumber, textOf, written, type Count, type Separator } from "../count";
import { changesIn, layersAfter } from "../layerEdits";
import type { Layer } from "../layers";

const count: Count = { before: "", after: " views", from: 0, to: 10_000, takes: 60, decimals: 0, separator: "comma" };
const says = (value: number, decimals: number, separator: Separator = "none") => written(value, { decimals, separator });

it("writes a number as the engine does", () => {
  expect([says(0, 0), says(99.6, 0), says(-0.4, 0), says(-0.04, 1), says(1234567, 0), says(2, 2)]).toEqual(["0", "100", "0", "0.0", "1234567", "2.00"]);
  expect([says(1234567.891, 2, "comma"), says(1234567.891, 2, "point"), says(-10_000, 1, "space"), says(999, 0, "comma"), says(1000, 0, "point")]).toEqual(["1,234,567.89", "1.234.567,89", "-10\u00a0000.0", "999", "1.000"]);
});

it("reads a number however it is typed", () => {
  const read = (separator: Separator, ...typed: string[]) => typed.map((t) => readNumber(t, separator));
  expect(read("comma", "10,000", "10 000", "10000", "1,234,567.89", "49.99", "49,99", "-5", "\u22125,5")).toEqual([10_000, 10_000, 10_000, 1_234_567.89, 49.99, 49.99, -5, -5.5]);
  expect(read("point", "10.000", "1.234.567,89", "49,99", "49.99", "1,125")).toEqual([10_000, 1_234_567.89, 49.99, 49.99, 1.125]);
  expect(read("none", "10,000", "1.125", "1.000.000")).toEqual([10_000, 1.125, 1_000_000]);
  expect(read("none", "ten", "", "1e5", "12 px")).toEqual([null, null, null, null]);
});

it("splits the text at the number, and never gets a second place for one", () => {
  expect(around("$ {number} a day")).toEqual({ before: "$ ", after: " a day" });
  expect(textOf({ before: "up {number}", after: " %" })).toBe("up {number} %");
  expect(atRest(count)).toBe("10,000 views");
});

it("changes only what is asked, and what the text reads as goes along", () => {
  const layer = { id: "n", kind: "text", words: atRest(count), count, start: 0, end: 120, x: 0, y: 0, opacity: 100 } as Layer;
  const seq = { fps: 30, layers: [layer], frame: { width: 1920, height: 1080, backdrop: "#000000" } };
  const after = (set: Partial<Count>) => layersAfter(seq, ["n"], { do: "count", set })[0]!;
  expect(changesIn(seq, ["n"], { do: "count", set: { to: 5 } })).toEqual([{ id: "n", patch: { count: { to: 5 } } }]);
  expect(changesIn(seq, ["n"], { do: "count", set: { before: "$" } })).toEqual([{ id: "n", patch: { words: "${number} views" } }]);
  expect(after({ to: 2500, separator: "point" })).toMatchObject({ words: "2.500 views", count: { ...count, to: 2500, separator: "point" } });
  expect(after({ before: "$", after: "" })).toMatchObject({ words: "$10,000", count: { ...count, before: "$", after: "" } });
});
