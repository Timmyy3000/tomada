import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { applyEffectOp, BLUR_LIMIT, blurOf, clampRadius, effectProblem, maxRadius, newEffectId } from "../effects";
import type { Clip, Effect, Sequence } from "../types";
import { blurFilter } from "../../features/viewer/Viewer";

const clip: Clip = { id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 30 };
const seq = { fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" }, tracks: [{ id: "t", ref: "V1" }], clips: [clip] } as unknown as Sequence;
const blur = (id: string, radius: number, bypass?: true): Effect => ({ id, effect: "blur", radius, ...(bypass ? { bypass } : {}) });

describe("clip effects (17A/B)", () => {
  it("adds blur radii in stack order, skipping bypassed ones", () => {
    expect(blurOf([])).toBe(0);
    // Blurs in one stack draw as one: √(12² + 4²); the bypassed one doesn't show.
    expect(blurOf([blur("fx1", 12), blur("fx2", 3, true), blur("fx3", 4)])).toBeCloseTo(Math.hypot(12, 4));
  });

  it("gives each new effect an id no other effect on the clip has", () => {
    expect(newEffectId(clip)).toBe("fx1");
    expect(newEffectId({ ...clip, effects: [blur("fx1", 1), blur("fx3", 1)] })).toBe("fx2");
  });

  it("keeps radii whole and in range", () => {
    expect(clampRadius(12.4)).toBe(12);
    expect(clampRadius(-5)).toBe(0);
    expect(clampRadius(500)).toBe(100);
  });

  it("adds, updates and removes one effect by id, as the engine does", () => {
    const stack = [blur("fx1", 1), blur("fx2", 2)];
    const op = { clipId: "c" };
    expect(applyEffectOp(stack, { ...op, type: "addEffect", effect: blur("fx3", 3) }).map((e) => e.id)).toEqual(["fx1", "fx2", "fx3"]);
    expect(applyEffectOp(stack, { ...op, type: "addEffect", effect: blur("fx3", 3), index: 0 }).map((e) => e.id)).toEqual(["fx3", "fx1", "fx2"]);
    expect(applyEffectOp(stack, { ...op, type: "addEffect", effect: blur("fx1", 9) })).toBe(stack);
    // Only the fields given change; bypass false is left out; index moves it.
    expect(applyEffectOp(stack, { ...op, type: "updateEffect", id: "fx2", patch: { radius: 9 } })).toEqual([blur("fx1", 1), blur("fx2", 9)]);
    const off = applyEffectOp(stack, { ...op, type: "updateEffect", id: "fx1", patch: { bypass: true } });
    expect(off[0]).toEqual(blur("fx1", 1, true));
    expect(applyEffectOp(off, { ...op, type: "updateEffect", id: "fx1", patch: { bypass: false } })[0]).toEqual(blur("fx1", 1));
    expect(applyEffectOp(stack, { ...op, type: "updateEffect", id: "fx1", patch: { index: 1 } }).map((e) => e.id)).toEqual(["fx2", "fx1"]);
    expect(applyEffectOp(stack, { ...op, type: "updateEffect", id: "nope", patch: { radius: 3 } })).toBe(stack);
    expect(applyEffectOp(stack, { ...op, type: "removeEffect", id: "fx1" })).toEqual([blur("fx2", 2)]);
  });

  it("applies effect ops to the clip, and an empty stack leaves no effects key", () => {
    const one = applyEdit(seq, { type: "addEffect", clipId: "c", effect: blur("fx1", 12) }, () => 30);
    expect(one.clips[0]!.effects).toEqual([blur("fx1", 12)]);
    expect(applyEdit(one, { type: "removeEffect", clipId: "c", id: "fx1" }, () => 30).clips[0]).not.toHaveProperty("effects");
  });

  it("skips clips on locked tracks", () => {
    const locked = { ...seq, tracks: [{ id: "t", ref: "V1", locked: true }] } as unknown as Sequence;
    expect(applyEdit(locked, { type: "addEffect", clipId: "c", effect: blur("fx1", 12) }, () => 30)).toEqual(locked);
  });

  it("draws blur in the viewer as a share of the frame width, preview first", () => {
    const blurred = { ...clip, effects: [blur("fx1", 12)] };
    expect(blurFilter(clip, seq, null)).toBeUndefined();
    expect(blurFilter(blurred, seq, null)).toBe(`blur(calc(${12 / 3 / 1920} * 100cqw))`);
    expect(blurFilter({ ...clip, effects: [blur("fx1", 12, true)] }, seq, null)).toBeUndefined();
    expect(blurFilter(blurred, seq, { clipId: "c", effects: [blur("fx1", 24)] })).toBe(`blur(calc(${24 / 3 / 1920} * 100cqw))`);
    expect(blurFilter(blurred, seq, { clipId: "other", effects: [] })).toBe(`blur(calc(${12 / 3 / 1920} * 100cqw))`);
  });
});

describe("the stacked blur cap (contract 0.29)", () => {
  const add = (radius: number) => ({ type: "addEffect" as const, clipId: "c", effect: blur("fx9", radius) });
  const three = [blur("fx1", 100), blur("fx2", 100), blur("fx3", 100, true)];
  it("counts √(r₁² + r₂² + …) with bypassed ones, as the engine's tests/clip_effects.rs does", () => {
    expect(effectProblem([blur("fx1", 100)], add(100))).toBeNull(); // 141
    expect(effectProblem(three, add(80))).toBeNull(); // 191
    expect(effectProblem(three, add(92))).toBe(BLUR_LIMIT); // 197
    expect(effectProblem(three, { type: "updateEffect", clipId: "c", id: "fx3", patch: { bypass: false } })).toBeNull();
  });
  it("refuses a radius change past the cap, and gives the most each blur may take", () => {
    const four = [...three, blur("fx4", 80)];
    expect(effectProblem(four, { type: "updateEffect", clipId: "c", id: "fx4", patch: { radius: 92 } })).toBe(BLUR_LIMIT);
    expect(maxRadius(four, "fx4")).toBe(82); // √(3 × 100² + 82²) = 191.6, 83 is 192.1
    expect(maxRadius([blur("fx1", 100)], "fx1")).toBe(100);
    expect(maxRadius(four)).toBe(21); // room for one more, up to 21
    expect(maxRadius([...three, blur("fx4", 82)])).toBe(11);
    expect(clampRadius(95, maxRadius(four, "fx4"))).toBe(82);
  });
  it("refuses a missing effect and a 33rd one", () => {
    expect(effectProblem([], { type: "removeEffect", clipId: "c", id: "fx1" })).toBe("That effect isn’t on this clip any more.");
    const many = Array.from({ length: 32 }, (_, i) => blur(`fx${i + 1}`, 1));
    expect(effectProblem(many, add(1))).toBe("A clip holds at most 32 effects.");
  });
});
