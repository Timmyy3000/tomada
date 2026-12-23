import { expect, it } from "vitest";
import { arrivalsOf, movedWord, spread, wordsIn } from "../arrivals";
import { changesIn, layersAfter } from "../layerEdits";
import type { Layer } from "../layers";

const line = (more: object = {}) => ({ id: "l", kind: "text", words: "one two three", start: 30, end: 120, x: 0, y: 0, opacity: 100, ...more }) as Layer;
const film = (l: Layer) => ({ fps: 30, layers: [l], frame: { width: 1920, height: 1080, backdrop: "#000000" } });

it("gives each word its time, as the engine does", () => {
  expect(arrivalsOf(line())).toBeNull();
  expect(arrivalsOf(line({ arrives: [0, 12, 30] }))).toEqual([0, 12, 30]);
  // Too few: the rest come with the last. Too many: kept, and not used.
  expect(arrivalsOf(line({ arrives: [0, 12] }))).toEqual([0, 12, 12]);
  expect(arrivalsOf(line({ arrives: [0, 1, 2, 3, 4] }))).toEqual([0, 1, 2]);
  const count = { before: "up ", after: " % now", from: 0, to: 10_000, takes: 30, decimals: 0, separator: "space" as const };
  expect(wordsIn({ words: "", count })).toEqual(["up", "10\u00a0000", "%", "now"]);
});

it("spreads them evenly, with time left to read the last", () => {
  expect(spread(3, 300, 30)).toEqual([0, 12, 24]);
  expect(spread(10, 100, 30)).toEqual([0, 8, 16, 24, 32, 40, 48, 56, 64, 72]);
  expect(spread(5, 3, 30)).toEqual([0, 1, 2, 2, 2]);
});

it("moves a word between the ones beside it, and within the text", () => {
  expect(movedWord([0, 12, 24], 1, 5.4, 90)).toEqual([0, 17, 24]);
  expect(movedWord([0, 12, 24], 1, 50, 90)).toEqual([0, 24, 24]);
  expect(movedWord([0, 12, 24], 1, -50, 90)).toEqual([0, 0, 24]);
  expect(movedWord([0, 12, 24], 2, 500, 90)).toEqual([0, 12, 89]);
  // An agent's own order is left to it.
  expect(movedWord([24, 0, 12], 1, 40, 90)).toEqual([24, 40, 12]);
});

it("is one edit, and a text cut short still shows every word", () => {
  const l = line({ arrives: [0, 30, 60] });
  expect(changesIn(film(l), ["l"], { do: "arrive", times: [0, 10, 60] })).toEqual([{ id: "l", patch: { arrives: [0, 10, 60] } }]);
  expect(layersAfter(film(l), ["l"], { do: "arrive", times: [] })[0]!.arrives).toBeUndefined();
  expect(layersAfter(film(l), ["l"], { do: "trim", edge: "end", by: -20 })[0]!.arrives).toEqual([0, 30, 60]);
  expect(layersAfter(film(l), ["l"], { do: "trim", edge: "end", by: -59 })[0]).toMatchObject({ end: 61, arrives: [0, 15, 30] });
  expect(layersAfter(film(l), ["l"], { do: "shift", by: 15 })[0]!.arrives).toEqual([0, 30, 60]);
});
