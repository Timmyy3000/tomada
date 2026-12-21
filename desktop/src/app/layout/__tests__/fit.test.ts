import { describe, expect, it } from "vitest";
import { fitLayout } from "../fit";
import { defaultLayout, DEFAULT_LAYOUT, LIMITS, type Layout } from "../types";

const wide = (left: number, right: number, timelineHeight: number | null = null): Layout => ({
  ...DEFAULT_LAYOUT,
  left: { ...DEFAULT_LAYOUT.left, width: left },
  right: { ...DEFAULT_LAYOUT.right, width: right },
  timelineHeight,
});
const viewerWidth = (w: number, f: { left: number; right: number }) => w - 16 - 44 - 24 - f.left - f.right;

describe("fitLayout", () => {
  it("21F at 2000 × 1081: Media 488, viewer 962, right 466, upper panes 551 (51%) and the timeline the rest", () => {
    const f = fitLayout({ width: 2000, height: 1081, layout: defaultLayout(2000), leftVisible: true, rightVisible: true });
    expect(f).toMatchObject({ left: 488, right: 466, timelineHeight: 450 });
    expect(viewerWidth(2000, f)).toBe(962);
    // toolbar 56 | gap 8 | upper | gap 8 | timeline | pad 8
    expect(1081 - 56 - 8 - 8 - f.timelineHeight - 8).toBe(551);
  });

  it("21F widths follow the window between their limits, and the timeline keeps 260 px", () => {
    expect(defaultLayout(1440)).toMatchObject({ left: { width: 351 }, right: { width: 336 } });
    expect(defaultLayout(1000)).toMatchObject({ left: { width: 300 }, right: { width: 320 } });
    expect(defaultLayout(3000)).toMatchObject({ left: { width: 488 }, right: { width: 466 } });
    expect(fitLayout({ width: 1280, height: 720, layout: DEFAULT_LAYOUT, leftVisible: true, rightVisible: true }).timelineHeight).toBe(273);
    expect(fitLayout({ width: 1280, height: 620, layout: DEFAULT_LAYOUT, leftVisible: true, rightVisible: true }).timelineHeight).toBe(260);
    // A height the user set is kept.
    expect(fitLayout({ width: 2000, height: 1081, layout: { ...DEFAULT_LAYOUT, timelineHeight: 300 }, leftVisible: true, rightVisible: true }).timelineHeight).toBe(300);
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
