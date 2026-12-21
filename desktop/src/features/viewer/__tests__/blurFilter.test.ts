import { describe, expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import type { Clip } from "../../../domain/types";
import { blurFilter } from "../Viewer";

// A keyed blur on a 1920-wide frame: radius 0 at the clip's start, 30 at frame 100. σ = radius / 3.
const seq = demoProject().sequence;
const clip: Clip = {
  id: "c",
  trackId: "t-v2",
  assetId: "m-product",
  start: 0,
  sourceIn: 0,
  duration: 200,
  effects: [{ id: "fx1", effect: "blur", radius: 12 }],
  keyframes: [{ property: "effect", effect: "fx1", param: "radius", keys: [{ at: 0, value: 0, ease: "linear" }, { at: 100, value: 30, ease: "linear" }] }],
};
const sigma = (radius: number) => `blur(calc(${radius / 3 / seq.frame.width} * 100cqw))`;

describe("the viewer's blur on a keyed radius (17F)", () => {
  it("reads the keys at the frame, not the static radius", () => {
    expect(blurFilter(clip, seq, null, 50)).toBe(sigma(15));
  });

  it("follows a radius slider being dragged, so nothing jumps on release (review P2)", () => {
    const dragging = { clipId: "c", dragged: "fx1", effects: [{ id: "fx1", effect: "blur" as const, radius: 24 }] };
    expect(blurFilter(clip, seq, dragging, 50)).toBe(sigma(24));
    // A preview that isn't a drag of this blur (a filter being tried) leaves its keyed radius to the keys.
    const trying = { clipId: "c", effects: [{ id: "fx1", effect: "blur" as const, radius: 12 }, { id: "fx2", effect: "blur" as const, radius: 12 }], label: "Blur" };
    expect(blurFilter(clip, seq, trying, 50)).toBe(sigma(Math.sqrt(15 * 15 + 12 * 12)));
  });
});
