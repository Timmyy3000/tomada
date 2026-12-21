import { describe, expect, it } from "vitest";
import { applyEdit, type EditOp } from "../edits";
import { DEFAULT_FRAME, keyframesOf, retimeRange, valueAt } from "../properties";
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
/** Every clip from the original keeps all three keys, each on its first source frame (the contract: kept, not cropped). */
const keysKept = (s: Sequence) => s.clips.every((c) => keyframesOf(c, { property: "scale" }).map((k) => k.at + c.sourceIn).join() === "0,120,200");

describe.each<Ease | undefined>([undefined, "smooth", "ease_in", "ease_out", "linear"])("keyframes keep their exact curve (%s)", (easing) => {
  it("through a split mid-segment, at every frame", () => {
    const before = curve(animated(easing));
    const s = run(animated(easing), { type: "split", clipIds: ["c"], at: 420 });
    same(curve(s), before);
    expect(keysKept(s)).toBe(true);
  });

  it("through two splits inside the same segment", () => {
    const before = curve(animated(easing));
    let s = run(animated(easing), { type: "split", clipIds: ["c"], at: 400 });
    s = run(s, { type: "split", clipIds: s.clips.map((c) => c.id), at: 440 });
    same(curve(s), before);
    expect(keysKept(s)).toBe(true);
  });

  it("through a start trim and an end trim cutting the same segment", () => {
    const before = curve(animated(easing));
    let s = run(animated(easing), { type: "trim", clipId: "c", edge: "start", delta: 20 });
    s = run(s, { type: "trim", clipId: "c", edge: "end", delta: -200 });
    const { after, before: expected } = covered(s, before);
    same(after, expected);
    expect(after).toHaveLength(20);
    expect(keysKept(s)).toBe(true);
  });

  it("through an end trim inside the last segment", () => {
    const before = curve(animated(easing));
    const s = run(animated(easing), { type: "trim", clipId: "c", edge: "end", delta: -70 });
    const { after, before: expected } = covered(s, before);
    same(after, expected);
    expect(keysKept(s)).toBe(true);
  });
});

describe("keys around a trimmed clip (docs/effects-keyframes-transitions.md, Timing)", () => {
  const scale = { property: "scale" } as const;
  const keys = (s: Sequence) => keyframesOf(s.clips[0]!, scale);

  it("shifts keys on a start trim so each stays on its source frame, and keeps the ones left outside", () => {
    const s = run(animated(), { type: "trim", clipId: "c", edge: "start", delta: 130 });
    expect(keys(s).map((k) => k.at)).toEqual([-130, -10, 70]);
    // Outside keys still shape the values inside: the first frame is on the 120 → 200 segment, not held at 38.
    expect(valueAt(s.clips[0]!, scale, s.clips[0]!.start)).toBeCloseTo(38 + (20 - 38) * (10 / 80), 6);
    // An end trim moves no key.
    const t = run(animated(), { type: "trim", clipId: "c", edge: "end", delta: -100 });
    expect(keys(t).map((k) => k.at)).toEqual([0, 120, 200]);
  });

  it("lets a key outside be changed but not a new one be made there, as set_keyframe does", () => {
    let s = run(animated(), { type: "trim", clipId: "c", edge: "end", delta: -100 });
    s = run(s, { type: "keyframe", clipId: "c", target: scale, at: 200, set: { value: 25 } });
    expect(keys(s).at(-1)).toMatchObject({ at: 200, value: 25 });
    s = run(s, { type: "keyframe", clipId: "c", target: scale, at: 180, set: { value: 25 } });
    expect(keys(s).map((k) => k.at)).toEqual([0, 120, 200]);
    // And it can be moved back into the clip.
    s = run(s, { type: "moveKeyframe", clipId: "c", target: scale, from: 200, to: 130 });
    expect(keys(s).map((k) => k.at)).toEqual([0, 120, 130]);
  });

  it("clamps an outside key's move to the nearer clip edge, and never further out (L20)", () => {
    const c = { duration: 180 } as Parameters<typeof retimeRange>[0];
    expect(retimeRange(c, 210, 190)).toBe(180);
    expect(retimeRange(c, 210, 230)).toBe(210);
    expect(retimeRange(c, 210, 100)).toBe(100);
    expect(retimeRange(c, -30, -10)).toBe(0);
    expect(retimeRange(c, -30, -40)).toBe(-30);
    expect(retimeRange(c, 50, 400)).toBe(179);
    expect(retimeRange(c, 50, -5)).toBe(0);
  });

  it("brings the static value back when the last key goes", () => {
    let s = animated();
    for (const at of [0, 120, 200]) s = run(s, { type: "keyframe", clipId: "c", target: scale, at, remove: true });
    expect(s.clips[0]!.keyframes).toBeUndefined();
    expect(valueAt(s.clips[0]!, scale, 400)).toBe(100);
    expect(s.clips[0]!.transform).toBeUndefined();
  });
});
