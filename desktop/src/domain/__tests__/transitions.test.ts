import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { cutOf, cutsOn, defaultSides, TITLES, droppedTransitions, newTransitionId, settleTransitions, spanOf, transitionProblem } from "../transitions";
import type { Clip, Sequence, Transition } from "../types";

// V1: a 0–180, b 180–720, c 720–960 (meeting); V2: d 360–600. A1: s 0–180 under a.
const clip = (id: string, trackId: string, start: number, duration: number): Clip => ({ id, trackId, assetId: "m", start, sourceIn: 0, duration });
const seq: Sequence = {
  fps: 30,
  frame: { width: 1920, height: 1080, backdrop: "#000000" },
  tracks: [
    { id: "v2", ref: "V2" },
    { id: "v1", ref: "V1" },
    { id: "a1", ref: "A1" },
  ] as Sequence["tracks"],
  clips: [clip("a", "v1", 0, 180), clip("b", "v1", 180, 540), clip("c", "v1", 720, 240), clip("d", "v2", 360, 240), clip("s", "a1", 0, 180), clip("s2", "a1", 180, 60)],
};
const dissolve = (over: Partial<Transition> = {}): Transition => ({ id: "tr1", transition: "dissolve", from: "a", to: "b", before: 6, after: 6, ...over });
const apply = (s: Sequence, op: Parameters<typeof applyEdit>[1]) => applyEdit(s, op, () => 100_000);

describe("transitions on cuts (17C/D/I)", () => {
  it("finds cuts between meeting clips on picture tracks only", () => {
    expect(cutsOn(seq, "v1")).toEqual([
      { from: "a", to: "b", trackId: "v1", at: 180 },
      { from: "b", to: "c", trackId: "v1", at: 720 },
    ]);
    expect(cutsOn(seq, "v2")).toEqual([]);
    expect(cutsOn(seq, "a1")).toEqual([]); // sound clips have no transitions
    expect(cutOf(seq, "a", "c")).toBeUndefined();
  });

  it("starts at six frames a side at 30 fps (12f, 0.4 s)", () => {
    expect(defaultSides(30)).toBe(6);
    expect(defaultSides(24)).toBe(5);
    expect(spanOf({ from: "a", to: "b", trackId: "v1", at: 240 }, { before: 6, after: 6 })).toEqual({ start: 234, end: 246 });
  });

  it("refuses what the engine refuses, with the reason", () => {
    expect(transitionProblem(seq, dissolve())).toBeNull();
    expect(transitionProblem(seq, dissolve({ to: "c" }))).toMatch(/meet/);
    expect(transitionProblem(seq, dissolve({ before: 0, after: 0 }))).toMatch(/at least one frame/);
    expect(transitionProblem(seq, dissolve({ before: -1 }))).toMatch(/at least one frame/);
    expect(transitionProblem(seq, dissolve({ before: 181 }))).toMatch(/start before/);
    expect(transitionProblem(seq, dissolve({ after: 541 }))).toMatch(/end after/);
    const one = { ...seq, transitions: [dissolve()] };
    expect(transitionProblem(one, dissolve({ id: "tr2" }))).toMatch(/already has/);
    // b is 540 frames: it can hold 300 after a→b plus 240 before b→c, not 241.
    const long = { ...seq, transitions: [dissolve({ after: 300 })] };
    expect(transitionProblem(long, dissolve({ id: "tr2", from: "b", to: "c", before: 241 }))).toMatch(/overlap/);
    expect(transitionProblem(long, dissolve({ id: "tr2", from: "b", to: "c", before: 240 }))).toBeNull();
  });

  it("adds, updates each side on its own, and removes, as one edit each; a refused op changes nothing", () => {
    const one = apply(seq, { type: "addTransition", transition: dissolve() });
    expect(one.transitions).toEqual([dissolve()]);
    // 17I: drag the start 3 frames earlier (9/6), then the end 2 frames later (9/8). The cut stays.
    const start = apply(one, { type: "updateTransition", id: "tr1", patch: { before: 9 } });
    expect(start.transitions![0]).toMatchObject({ before: 9, after: 6 });
    const end = apply(start, { type: "updateTransition", id: "tr1", patch: { after: 8 } });
    expect(end.transitions![0]).toMatchObject({ before: 9, after: 8 });
    expect(end.clips).toEqual(seq.clips); // clip timing (and the sound) unchanged
    expect(apply(end, { type: "updateTransition", id: "tr1", patch: { after: 0, before: 0 } })).toBe(end);
    expect(apply(end, { type: "addTransition", transition: dissolve({ id: "tr2" }) })).toBe(end);
    expect(apply(end, { type: "removeTransition", id: "tr1" })).not.toHaveProperty("transitions");
  });

  it("drops a transition when an edit separates its clips, and shortens a side that no longer fits", () => {
    const one = apply(seq, { type: "addTransition", transition: dissolve({ before: 6, after: 30 }) });
    const moved = apply(one, { type: "move", clipIds: ["b"], delta: 10 });
    expect(moved).not.toHaveProperty("transitions");
    expect(droppedTransitions(one, moved).map((t) => t.id)).toEqual(["tr1"]);
    expect(droppedTransitions(one, apply(one, { type: "removeTransition", id: "tr1" }), ["tr1"])).toEqual([]);
    // a shrinks to 20 frames, still meeting b: the 30-frame side before the cut is shortened to fit it.
    const short = settleTransitions({ ...one, clips: one.clips.map((c) => (c.id === "a" ? { ...c, start: 160, duration: 20 } : c)), transitions: [dissolve({ before: 30 })] });
    expect(short.transitions![0]).toMatchObject({ before: 20, after: 6 });
    expect(settleTransitions(one)).toBe(one);
  });

  it("names new transitions tr1, tr2…", () => {
    expect(newTransitionId(seq)).toBe("tr1");
    expect(newTransitionId({ ...seq, transitions: [dissolve()] })).toBe("tr2");
  });

  it("gives titles no cuts yet, and says so if one is asked for (review P2)", () => {
    const title = (id: string, start: number): Clip => ({ ...clip(id, "v2", start, 90), assetId: "", text: { words: id, font: "DM Sans", weight: "Semibold", size: 64, align: "center", color: "#FFFFFF", background: false } });
    const titles: Sequence = { ...seq, clips: [title("t1", 0), title("t2", 90), clip("d", "v2", 180, 60)] };
    // t1 → t2 meet, and so do t2 → d, but neither is a cut a dissolve can go on.
    expect(cutsOn(titles, "v2")).toEqual([]);
    expect(cutOf(titles, "t1", "t2")).toBeUndefined();
    expect(transitionProblem(titles, dissolve({ from: "t1", to: "t2" }))).toBe(TITLES);
    expect(transitionProblem(titles, dissolve({ from: "t2", to: "d" }))).toBe(TITLES);
  });
});
