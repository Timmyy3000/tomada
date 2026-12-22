import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { growAbout, keyedReason, moveBy, moveInTime, opacityOf, placeOf, setColor, setOpacity, setWords, trimTo, wordsOf, type LayerChange } from "../layerEdits";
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
const group = groupsOf(layers, 30)[0]!;
const we = group.items!.find((b) => b.label === "We")!;
const after = (changes: LayerChange[], of = layers) => applyEdit({ fps: 30, frame: { width: 1920, height: 1080 }, tracks: [], clips: [], layers: of } as unknown as Sequence, { type: "layers", changes }, () => 0).layers!;
const pick = <K extends keyof Layer>(l: readonly Layer[], ...k: K[]) => l.map((x) => k.map((key) => x[key]));

describe("changing text and graphics by hand", () => {
  it("changes a word in both its states, and only the colour it settles in", () => {
    expect(wordsOf(we)).toBe("We");
    expect(wordsOf(group)).toBeUndefined();
    expect(pick(after(setWords(we, "They")), "words").flat()).toEqual([undefined, "They", "They", "are"]);
    expect(pick(after(setColor(we, "#00ff00")), "color").flat()).toEqual([undefined, "#ff6a4d", "#00ff00", "#ffffff"]);
  });

  it("moves a group as one, and makes it bigger with everything in its place", () => {
    expect(placeOf(group)).toEqual({ x: 0, y: 80 });
    expect(pick(after(moveBy(group, 5, -10)), "x", "y")).toEqual([[5, 70], [15, 80], [15, 80], [115, 80]]);
    const big = after(growAbout(group, 2, { x: 10, y: 90 }));
    expect(pick(big, "x", "y", "size", "scale")).toEqual([[-10, 70, undefined, 200], [10, 90, 200, undefined], [10, 90, 200, undefined], [210, 90, 200, undefined]]);
  });

  it("fades a group as a whole, a lighter shade staying lighter", () => {
    expect(opacityOf(group)).toBe(100);
    expect(pick(after(setOpacity(group, 50)), "opacity").flat()).toEqual([20, 50, 50, 50]);
    const gone = after(setOpacity(group, 0));
    expect(pick(after(setOpacity({ ...group, layers: gone } as LayerBar, 30), gone), "opacity").flat()).toEqual([30, 30, 30, 30]);
  });

  it("moves in time together, not before the film begins", () => {
    expect(moveInTime(group, 5).changes).toHaveLength(4);
    expect(moveInTime(group, -99).by).toBe(-8);
    expect(pick(after(moveInTime(group, -99).changes), "start", "end")).toEqual([[0, 52], [2, 7], [7, 52], [12, 52]]);
    // One with no end of its own still goes to the film's.
    const open = [text("a-1", "a", 10, 300, { open: true })];
    expect(pick(after(moveInTime(groupsOf(open, 30)[0]!, 5).changes, open), "start", "end")).toEqual([[15, 300]]);
  });

  it("trims what reaches the edge, cuts what would go past it, and leaves every layer a frame", () => {
    const times = (c: { changes: LayerChange[] }) => pick(after(c.changes), "start", "end");
    // Longer: only what ends with the group.
    expect(times(trimTo(group, "end", 80))).toEqual([[8, 80], [10, 15], [15, 80], [20, 80]]);
    expect(times(trimTo(group, "end", 40))).toEqual([[8, 40], [10, 15], [15, 40], [20, 40]]);
    // As far as the last one to come on.
    expect(trimTo(group, "end", 3).at).toBe(21);
    expect(times(trimTo(group, "start", 12))).toEqual([[12, 60], [12, 15], [15, 60], [20, 60]]);
    expect(trimTo(group, "start", 99).at).toBe(14);
    expect(times(trimTo(group, "start", 0))).toEqual([[0, 60], [10, 15], [15, 60], [20, 60]]);
  });

  it("says when a value is animated, and so the agent's", () => {
    const keyed = groupsOf([text("a-1", "a", 0, 9, { keyed: ["position", "scale"] })], 30)[0]!;
    expect(keyedReason(keyed, "scale")).toContain("animated");
    expect(keyedReason(keyed, "opacity")).toBeNull();
  });

  it("deletes layers, and leaves no empty list", () => {
    const seq = { clips: [], tracks: [], layers } as unknown as Sequence;
    expect(applyEdit(seq, { type: "removeLayers", ids: ["line-shade"] }, () => 0).layers).toHaveLength(3);
    expect(applyEdit(seq, { type: "removeLayers", ids: layers.map((l) => l.id) }, () => 0)).not.toHaveProperty("layers");
  });
});
