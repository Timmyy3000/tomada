import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { changesTo, HandChanges, keyedReason, layersAfter, opacityOf, placeOf, shiftBy, trimBy, wordsOf, type LayerAct } from "../layerEdits";
import { groupsOf, type Layer, type LayerBar } from "../layers";
import type { Sequence } from "../types";

const text = (id: string, words: string, start: number, end: number, more: Partial<Layer> = {}): Layer => ({ id, kind: "text", words, start, end, x: 0, y: 0, size: 100, opacity: 100, ...more });
/** "We are", orange then white, over a shade that is lighter. */
const layers: Layer[] = [
  { id: "line-shade", kind: "vector", start: 8, end: 60, x: 0, y: 80, opacity: 40 },
  text("line-we-hot-1", "We", 10, 15, { x: 10, y: 90, color: "#ff6a4d" }),
  text("line-we-2", "We", 15, 60, { x: 10, y: 90, color: "#ffffff" }),
  text("line-are-3", "are", 20, 60, { x: 110, y: 90, color: "#ffffff" }),
];
const barOf = (of: Layer[]): LayerBar => groupsOf(of, 30)[0]!;
const group = barOf(layers);
const wordIn = (of: Layer[], label: string) => barOf(of).items!.find((b) => b.label === label)!;
const we = wordIn(layers, "We");
const after = (bar: LayerBar, act: LayerAct, of = layers) => layersAfter({ layers: of, fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" } }, bar.layers.map((l) => l.id), act);
const pick = <K extends keyof Layer>(l: readonly Layer[], ...k: K[]) => l.map((x) => k.map((key) => x[key]));

describe("changing text and graphics by hand", () => {
  it("changes a word in both its states, and only the colour it settles in", () => {
    expect(wordsOf(we)).toBe("We");
    expect(wordsOf(group)).toBeUndefined();
    expect(pick(after(we, { do: "words", words: "They" }), "words").flat()).toEqual([undefined, "They", "They", "are"]);
    expect(pick(after(we, { do: "color", color: "#00ff00" }), "color").flat()).toEqual([undefined, "#ff6a4d", "#00ff00", "#ffffff"]);
  });

  it("moves a group as one, and makes it bigger with everything in its place", () => {
    expect(placeOf(group)).toEqual({ x: 0, y: 80 });
    expect(pick(after(group, { do: "place", x: 5 }), "x", "y")).toEqual([[5, 80], [15, 90], [15, 90], [115, 90]]);
    // About a point 10, 10 from its place.
    expect(pick(after(group, { do: "grow", by: 2, about: { x: 10, y: 10 } }), "x", "y", "size", "scale")).toEqual([[-10, 70, undefined, 200], [10, 90, 200, undefined], [10, 90, 200, undefined], [210, 90, 200, undefined]]);
  });

  it("does the second of two quick changes on top of the first, and beside an agent's", () => {
    const once = after(group, { do: "move", dx: 5, dy: 0 });
    expect(pick(after(group, { do: "move", dx: 7, dy: 1 }, once), "x")).toEqual([[12], [22], [22], [122]]);
    // An agent has moved it and deleted a word while it was dragged.
    const theirs = layers.filter((l) => l.id !== "line-are-3").map((l) => ({ ...l, y: l.y + 100 }));
    expect(pick(after(group, { do: "grow", by: 2, about: { x: 0, y: 0 } }, theirs), "x", "y")).toEqual([[0, 180], [20, 200], [20, 200]]);
    expect(() => after(group, { do: "move", dx: 1, dy: 0 }, [text("other-1", "x", 0, 5)])).toThrow("isn't in the project any more");
  });

  it("fades a group as a whole, a lighter shade staying lighter, also back from nothing", () => {
    expect(opacityOf(group)).toBe(100);
    expect(pick(after(group, { do: "opacity", to: 50 }), "opacity").flat()).toEqual([20, 50, 50, 50]);
    const gone = after(group, { do: "opacity", to: 0 });
    const balance = Object.fromEntries(layers.map((l) => [l.id, l.opacity]));
    expect(pick(after(group, { do: "opacity", to: 50, balance }, gone), "opacity").flat()).toEqual([20, 50, 50, 50]);
    expect(pick(after(group, { do: "opacity", to: 30 }, gone), "opacity").flat()).toEqual([30, 30, 30, 30]);
  });

  it("moves in time together, not before the film begins", () => {
    expect(shiftBy(group, -99)).toBe(-8);
    expect(pick(after(group, { do: "shift", by: -99 }), "start", "end")).toEqual([[0, 52], [2, 7], [7, 52], [12, 52]]);
    // One with no end of its own still goes to the film's.
    const open = [text("a-1", "a", 10, 300, { open: true })];
    expect(pick(after(barOf(open), { do: "shift", by: 5 }, open), "start", "end")).toEqual([[15, 300]]);
  });

  it("trims what reaches the edge or goes past it, a word with its changes, and leaves everything a frame", () => {
    const times = (edge: "start" | "end", to: number) => pick(after(group, { do: "trim", edge, by: to - group[edge] }), "start", "end");
    expect(times("end", 80)).toEqual([[8, 80], [10, 15], [15, 80], [20, 80]]);
    expect(times("end", 40)).toEqual([[8, 40], [10, 15], [15, 40], [20, 40]]);
    // As far as the last one to come on.
    expect(trimBy(group, "end", -99)).toBe(21 - 60);
    // The orange goes along with the start of its word: it isn't eaten up.
    expect(times("start", 12)).toEqual([[12, 60], [12, 17], [17, 60], [20, 60]]);
    expect(times("start", 0)).toEqual([[0, 60], [10, 15], [15, 60], [20, 60]]);
    // Two states need two frames.
    expect(trimBy(we, "start", 99)).toBe(58 - 10);
    expect(pick(after(we, { do: "trim", edge: "start", by: 99 }), "start", "end").slice(1, 3)).toEqual([[58, 59], [59, 60]]);
  });

  it("keeps the way in with the start and the way out with the end, both shorter once they no longer fit", () => {
    // In for 10 frames, out for the last 20 of 100.
    const card = [text("card-1", "Hi", 0, 100, { moves: [[0, 10], [80, 100]] })];
    const retime = (by: number) => changesTo(barOf(card), { do: "trim", edge: "end", by })[0]!.patch.retime!;
    expect(retime(-40)).toEqual({ start: 0, end: 100, to: { start: 0, end: 60 }, out: [[80, 100]], pace: 1 });
    expect(retime(50).pace).toBe(1);
    expect(retime(-85).pace).toBe(0.5);
    // What fills all of its time is squeezed only by as much as it is cut.
    const busy = [text("card-1", "Hi", 0, 100, { moves: [[0, 80], [30, 100]] })];
    expect(changesTo(barOf(busy), { do: "trim", edge: "end", by: -1 })[0]!.patch.retime!.pace).toBeCloseTo(0.99);
  });

  it("keeps a word that changes colour while it moves in whole, however it is trimmed", () => {
    // Orange for 12 of its 20 frames; its movement takes 14, so it goes on in the white: near the end by the clock.
    const word = [text("w-hot-1", "Hi", 0, 12, { color: "#ff0000", moves: [[0, 14]] }), text("w-2", "Hi", 12, 20, { color: "#ffffff", moves: [[0, 14]] })];
    for (const [edge, by] of [["end", 40], ["end", -6], ["start", 5], ["start", -0]] as const) {
      const [hot, white] = after(barOf(word), { do: "trim", edge, by }, word);
      expect([edge, by, hot!.end]).toEqual([edge, by, white!.start]);
      expect([edge, by, hot!.end - hot!.start]).toEqual([edge, by, by === -6 ? 12 : 12]);
    }
    // Changes that overlap by a frame, or leave one, are one change too: never a gap that grows.
    for (const second of [49, 51]) {
      const loose = [text("w-hot-1", "Hi", 0, 50, { color: "#ff0000" }), text("w-2", "Hi", second, 100, { color: "#ffffff" })];
      const [a, b] = after(barOf(loose), { do: "trim", edge: "end", by: 60 }, loose);
      expect(b!.start - a!.end).toBe(second - 50);
    }
  });

  it("turns to the angle asked for, however often it is asked", () => {
    const once = after(we, { do: "turn", to: 30 });
    expect(pick(after(we, { do: "turn", to: 40 }, once), "turn").flat()).toEqual([undefined, 40, 40, undefined]);
  });

  it("turns a thing about its middle, and a group about its own", () => {
    expect(pick(after(we, { do: "turn", by: 190 }), "turn").flat()).toEqual([undefined, -170, -170, undefined]);
    const mids = Object.fromEntries(layers.map((l) => [l.id, { x: 0, y: 0 }]));
    const [shade, first] = pick(after(group, { do: "turn", by: 90, about: { x: 10, y: 10 }, mids }), "x", "y", "turn");
    expect(shade!.map((v) => Math.round(v!))).toEqual([20, 80, 90]);
    expect(first!.map((v) => Math.round(v!))).toEqual([10, 90, 90]);
    // It is still read as the line it is.
    expect(barOf(after(group, { do: "turn", by: 60, about: { x: 10, y: 10 }, mids })).label).toBe("We are");
  });

  it("goes back to how it was before the first change by hand, and leaves what an agent set since", () => {
    const hand = new HandChanges();
    const drawing: Layer[] = [{ id: "logo-1", kind: "vector", start: 0, end: 9, x: 5, y: 5, scale: 25, placed: 0.25, opacity: 80 }];
    const bar = barOf(drawing);
    const go = (from: Layer[], act: LayerAct) => {
      const to = after(bar, act, from);
      hand.note(from, to, ["logo-1"]);
      return to;
    };
    expect(hand.back(drawing)).toBeNull();
    const big = go(go(drawing, { do: "grow", by: 4, about: { x: 0, y: 0 } }), { do: "move", dx: 3, dy: 0 });
    expect(big[0]).toMatchObject({ scale: 100, placed: 1, x: 8 });
    const back = after(bar, { do: "restore", to: hand.back(big)! }, big);
    expect(back).toEqual(drawing);
    expect(hand.back(back)).toBeNull();
    // An agent has moved it since: that stays, and the size goes back.
    const theirs = big.map((l) => ({ ...l, x: 400 }));
    expect(hand.back(theirs)).toEqual({ "logo-1": { scale: 25, placed: 0.25 } });
  });

  it("says when a value is animated, and so the agent's", () => {
    const keyed = barOf([text("a-1", "a", 0, 9, { keys: { position: [0, 3], scale: [0, 3] } })]);
    expect(keyedReason(keyed, "scale")).toContain("animated");
    expect(keyedReason(keyed, "opacity")).toBeNull();
  });

  it("deletes layers, and leaves no empty list", () => {
    const seq = { clips: [], tracks: [], layers } as unknown as Sequence;
    expect(applyEdit(seq, { type: "removeLayers", ids: ["line-shade"] }, () => 0).layers).toHaveLength(3);
    expect(applyEdit(seq, { type: "removeLayers", ids: layers.map((l) => l.id) }, () => 0)).not.toHaveProperty("layers");
  });
});
