import { describe, expect, it } from "vitest";
import { fitLayout } from "../fit";
import { DEFAULT_LAYOUT, LIMITS, type Layout } from "../types";

const wide = (left: number, right: number, timelineHeight: number | null = null): Layout => ({
  ...DEFAULT_LAYOUT,
  left: { ...DEFAULT_LAYOUT.left, width: left },
  right: { ...DEFAULT_LAYOUT.right, width: right },
  timelineHeight,
});
const viewerWidth = (w: number, f: { left: number; right: number }) => w - 16 - 44 - 24 - f.left - f.right;

describe("fitLayout", () => {
  it("keeps the 11L defaults at 1440 × 900", () => {
    const f = fitLayout({ width: 1440, height: 900, layout: DEFAULT_LAYOUT, leftVisible: true, rightVisible: true });
    expect(f).toMatchObject({ left: 240, right: 320, timelineHeight: null });
  });

  it("shrinks both sides in proportion to their slack so the viewer keeps its minimum", () => {
    const layout = wide(480, 560);
    const f = fitLayout({ width: 1100, height: 700, layout, leftVisible: true, rightVisible: true });
    expect(viewerWidth(1100, f)).toBe(LIMITS.viewer.minWidth);
    // Slack 280 on the left, 280 on the right: equal cuts.
    expect(f.left - LIMITS.left.min).toBe(f.right - LIMITS.right.min);
    // The stored preference is untouched.
    expect(layout.left.width).toBe(480);
  });

  it("stops at the minimums and lets the grid overflow rather than hide a panel", () => {
    const f = fitLayout({ width: 800, height: 700, layout: wide(480, 560), leftVisible: true, rightVisible: true });
    expect(f).toMatchObject({ left: LIMITS.left.min, right: LIMITS.right.min });
  });

  it("gives hidden columns no width and the room to the other side", () => {
    const f = fitLayout({ width: 1024, height: 640, layout: wide(480, 560), leftVisible: false, rightVisible: true });
    expect(f.left).toBe(0);
    expect(f.right).toBe(560);
    expect(f.rightMax).toBe(LIMITS.right.max);
  });

  it("caps the timeline so the viewer keeps its minimum height", () => {
    const f = fitLayout({ width: 1024, height: 640, layout: wide(240, 320, 640), leftVisible: true, rightVisible: true });
    expect(f.timelineMax).toBe(640 - 56 - 16 - 8 - LIMITS.viewer.minHeight);
    expect(f.timelineHeight).toBe(f.timelineMax);
  });
});
