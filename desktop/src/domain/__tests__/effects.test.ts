import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { blurOf, clampRadius, newEffectId, updateEffect } from "../effects";
import type { Clip, Effect, Sequence } from "../types";
import { blurFilter } from "../../features/viewer/Viewer";

const clip: Clip = { id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 30 };
const seq = { fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" }, tracks: [{ id: "t", ref: "V1" }], clips: [clip] } as unknown as Sequence;
const blur = (id: string, radius: number, bypass?: true): Effect => ({ id, kind: "blur", radius, ...(bypass ? { bypass } : {}) });

describe("clip effects (17A/B)", () => {
  it("adds blur radii in stack order, skipping bypassed ones", () => {
    expect(blurOf([])).toBe(0);
    expect(blurOf([blur("fx1", 12), blur("fx2", 3, true), blur("fx3", 4)])).toBe(16);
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

  it("changes or drops one effect by id and keeps the others in order", () => {
    const stack = [blur("fx1", 1), blur("fx2", 2), blur("fx3", 3)];
    expect(updateEffect(stack, "fx2", (e) => ({ ...e, radius: 9 })).map((e) => e.radius)).toEqual([1, 9, 3]);
    expect(updateEffect(stack, "fx2", () => null).map((e) => e.id)).toEqual(["fx1", "fx3"]);
  });

  it("replaces a clip's stack as one edit, and an empty stack leaves no effects key", () => {
    const one = applyEdit(seq, { type: "effects", clipId: "c", effects: [blur("fx1", 12)] }, () => 30);
    expect(one.clips[0]!.effects).toEqual([blur("fx1", 12)]);
    expect(applyEdit(one, { type: "effects", clipId: "c", effects: [] }, () => 30).clips[0]).not.toHaveProperty("effects");
  });

  it("skips clips on locked tracks", () => {
    const locked = { ...seq, tracks: [{ id: "t", ref: "V1", locked: true }] } as unknown as Sequence;
    expect(applyEdit(locked, { type: "effects", clipId: "c", effects: [blur("fx1", 12)] }, () => 30)).toEqual(locked);
  });

  it("draws blur in the viewer as a share of the frame width, preview first", () => {
    const blurred = { ...clip, effects: [blur("fx1", 12)] };
    expect(blurFilter(clip, seq, null)).toBeUndefined();
    expect(blurFilter(blurred, seq, null)).toBe(`blur(calc(${12 / 1920} * 100cqw))`);
    expect(blurFilter({ ...clip, effects: [blur("fx1", 12, true)] }, seq, null)).toBeUndefined();
    expect(blurFilter(blurred, seq, { clipId: "c", effects: [blur("fx1", 24)] })).toBe(`blur(calc(${24 / 1920} * 100cqw))`);
    expect(blurFilter(blurred, seq, { clipId: "other", effects: [] })).toBe(`blur(calc(${12 / 1920} * 100cqw))`);
  });
});
