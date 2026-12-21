import { describe, expect, it } from "vitest";
import { applyEdit, type EditOp } from "../edits";
import { DEFAULT_FRAME, keyframesOf, valueAt } from "../properties";
import type { Ease, Sequence } from "../types";

// One clip at 360 for 240 frames, scale 30 % at +0, 38 % at +120 and 20 % at +200.
function animated(easing?: Ease): Sequence {
  let s: Sequence = {
    fps: 30,
    frame: { ...DEFAULT_FRAME },
    tracks: [{ id: "t", ref: "V1", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null }],
    clips: [{ id: "c", trackId: "t", assetId: "m", start: 360, sourceIn: 0, duration: 240 }],
  };
  for (const [at, value] of [
    [0, 30],
    [120, 38],
    [200, 20],
  ] as const)
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at, set: easing ? { value, ease: easing } : { value } });
  return s;
}
const run = (s: Sequence, op: EditOp) => applyEdit(s, op, () => Number.MAX_SAFE_INTEGER);

/** The scale shown at every frame of the original clip's range, from whichever clip covers it. */
function curve(s: Sequence): number[] {
  const out: number[] = [];
  for (let f = 360; f < 600; f++) {
    const c = s.clips.find((x) => f >= x.start && f < x.start + x.duration);
    out.push(c ? valueAt(c, { property: "scale" }, f) : NaN);
  }
  return out;
}
const covered = (s: Sequence, before: number[]) => {
  const after = curve(s);
  return { after: after.filter((v) => !Number.isNaN(v)), before: before.filter((_, i) => !Number.isNaN(after[i]!)) };
};
/** Same values within 1e-6 (rounding only). */
function same(a: number[], b: number[]) {
  expect(a).toHaveLength(b.length);
  a.forEach((v, i) => expect(Number.isNaN(v) ? v : Math.abs(v - b[i]!)).toBeLessThan(1e-6));
}
const keysInside = (s: Sequence) => s.clips.every((c) => (keyframesOf(c, { property: "scale" }) ?? []).every((k) => k.at >= 0 && k.at < c.duration));

describe.each<Ease | undefined>([undefined, "smooth", "ease_in", "ease_out", "linear"])("keyframes keep their exact curve (%s)", (easing) => {
  it("through a split mid-segment, at every frame", () => {
    const before = curve(animated(easing));
    const s = run(animated(easing), { type: "split", clipIds: ["c"], at: 420 });
    same(curve(s), before);
    expect(keysInside(s)).toBe(true);
  });

  it("through two splits inside the same segment", () => {
    const before = curve(animated(easing));
    let s = run(animated(easing), { type: "split", clipIds: ["c"], at: 400 });
    s = run(s, { type: "split", clipIds: s.clips.map((c) => c.id), at: 440 });
    same(curve(s), before);
    expect(keysInside(s)).toBe(true);
  });

  it("through a start trim and an end trim cutting the same segment", () => {
    const before = curve(animated(easing));
    let s = run(animated(easing), { type: "trim", clipId: "c", edge: "start", delta: 20 });
    s = run(s, { type: "trim", clipId: "c", edge: "end", delta: -200 });
    const { after, before: expected } = covered(s, before);
    same(after, expected);
    expect(after).toHaveLength(20);
    expect(keysInside(s)).toBe(true);
  });

  it("through an end trim inside the last segment", () => {
    const before = curve(animated(easing));
    const s = run(animated(easing), { type: "trim", clipId: "c", edge: "end", delta: -70 });
    const { after, before: expected } = covered(s, before);
    same(after, expected);
    expect(keysInside(s)).toBe(true);
  });
});

describe("editing a cropped segment", () => {
  it("changing a key's easing replaces the remembered curve part", () => {
    let s = run(animated("ease_in"), { type: "split", clipIds: ["c"], at: 420 });
    const right = s.clips.find((c) => c.start === 420)!;
    expect(keyframesOf(right, { property: "scale" }).find((k) => k.at === 60)!.span).toBeDefined();
    s = run(s, { type: "keyframe", clipId: right.id, target: { property: "scale" }, at: 60, set: { value: 38, ease: "linear" } });
    expect(keyframesOf(s.clips.find((c) => c.id === right.id)!, { property: "scale" }).find((k) => k.at === 60)!.span).toBeUndefined();
  });

  it("inserting a key leaves later cropped segments exactly as they were", () => {
    // Trim both edges into different segments: keys at 0, 100 (cropped start) and 149 (cropped end).
    let s = run(animated(), { type: "trim", clipId: "c", edge: "start", delta: 20 });
    s = run(s, { type: "trim", clipId: "c", edge: "end", delta: -70 });
    const keys = keyframesOf(s.clips[0]!, { property: "scale" });
    expect(keys.map((k) => k.at)).toEqual([0, 100, 149]);
    expect(keys[1]!.span).toBeDefined();
    expect(keys[2]!.span).toBeDefined();
    const before = Array.from({ length: 50 }, (_, i) => valueAt(s.clips[0]!, { property: "scale" }, s.clips[0]!.start + 100 + i));
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 50, set: { value: 33 } });
    const after = Array.from({ length: 50 }, (_, i) => valueAt(s.clips[0]!, { property: "scale" }, s.clips[0]!.start + 100 + i));
    same(after, before);
    expect(keyframesOf(s.clips[0]!, { property: "scale" }).find((k) => k.at === 100)!.span).toBeUndefined();
    expect(keyframesOf(s.clips[0]!, { property: "scale" }).find((k) => k.at === 149)!.span).toBeDefined();
  });

  it("removing a key lets the merged segment follow its full curve", () => {
    // Keys at 0, 100 and 200, all smooth (asked for: a new key eases linearly); the end trim cuts the last segment at 189.
    let s = animated("smooth");
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 120, remove: true });
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 100, set: { value: 38 } });
    s = run(s, { type: "trim", clipId: "c", edge: "end", delta: -50 });
    expect(keyframesOf(s.clips[0]!, { property: "scale" }).map((k) => k.at)).toEqual([0, 100, 189]);
    expect(keyframesOf(s.clips[0]!, { property: "scale" })[2]!.span).toBeDefined();
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 100, remove: true });
    const [a, b] = keyframesOf(s.clips[0]!, { property: "scale" });
    expect([a!.at, b!.at]).toEqual([0, 189]);
    expect(b!.span).toBeUndefined();
    const smooth = (t: number) => t * t * (3 - 2 * t);
    const want = Array.from({ length: 190 }, (_, i) => a!.value + (b!.value - a!.value) * smooth(i / 189));
    same(
      want.map((_, i) => valueAt(s.clips[0]!, { property: "scale" }, s.clips[0]!.start + i)),
      want,
    );
  });
});

