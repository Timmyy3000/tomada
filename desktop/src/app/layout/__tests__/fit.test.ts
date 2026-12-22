import { describe, expect, it } from "vitest";
import { fitLayout } from "../fit";
import { defaultLayout, DEFAULT_LAYOUT, LIMITS, type Layout } from "../types";

const wide = (left: number, right: number, timelineHeight: number | null = null): Layout => ({
  ...DEFAULT_LAYOUT,
  left: { ...DEFAULT_LAYOUT.left, width: left },
  right: { ...DEFAULT_LAYOUT.right, width: right },
  timelineHeight,
});
const viewerWidth = (w: number, f: { left: number; right: number }) => w - 8 - 56 - 24 - f.left - f.right;

describe("fitLayout", () => {
  it("at 1440 × 900: Media 264, viewer 660, right 428, the picture's row 430 and the timeline 406", () => {
    const f = fitLayout({ width: 1440, height: 900, layout: defaultLayout(1440), leftVisible: true, rightVisible: true });
    expect(f).toMatchObject({ left: 264, right: 428, timelineHeight: 406 });
    expect(viewerWidth(1440, f)).toBe(660);
    // toolbar 48 | upper | gap 8 | timeline | pad 8
    expect(900 - 48 - 8 - f.timelineHeight - 8).toBe(430);
  });

  it("first-run widths follow the window: the left one gives way first, then the right one", () => {
    expect(defaultLayout(1100)).toMatchObject({ left: { width: 208 }, right: { width: 328 } });
    expect(defaultLayout(1340)).toMatchObject({ left: { width: 208 }, right: { width: 384 } });
    expect(defaultLayout(1400)).toMatchObject({ left: { width: 224 }, right: { width: 428 } });
    expect(defaultLayout(1920)).toMatchObject({ left: { width: 384 }, right: { width: 460 } });
    expect(defaultLayout(3000)).toMatchObject({ left: { width: 384 }, right: { width: 460 } });
    const f = (height: number, layout = DEFAULT_LAYOUT) => fitLayout({ width: 1920, height, layout, leftVisible: true, rightVisible: true }).timelineHeight;
    expect([f(1080), f(700), f(540)]).toEqual([424, 300, 260]);
    // A height the user set is kept.
    expect(f(1081, { ...DEFAULT_LAYOUT, timelineHeight: 300 })).toBe(300);
  });

  it("untouched, the smallest window is Media 208, viewer 476, right 328", () => {
    const f = fitLayout({ width: 1100, height: 700, layout: defaultLayout(1100), leftVisible: true, rightVisible: true });
    expect([f.left, viewerWidth(1100, f), f.right]).toEqual([208, 476, 328]);
    // The viewer keeps its 660 for as long as the panels have something to give.
    for (const w of [1284, 1340, 1384, 1440]) expect(viewerWidth(w, fitLayout({ width: w, height: 800, layout: defaultLayout(w), leftVisible: true, rightVisible: true }))).toBe(660);
  });

  it("in a narrow window the left panels give way first, then the right ones, so the viewer keeps its minimum", () => {
    const layout = wide(480, 500);
    const f = (width: number) => fitLayout({ width, height: 700, layout, leftVisible: true, rightVisible: true });
    expect(f(1200)).toMatchObject({ left: 292, right: 500 });
    expect(f(1100)).toMatchObject({ left: 208, right: 484 });
    expect(viewerWidth(1100, f(1100))).toBe(LIMITS.viewer.minWidth);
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
    expect(f.timelineMax).toBe(640 - 48 - 8 - 8 - LIMITS.viewer.minHeight);
    expect(f.timelineHeight).toBe(f.timelineMax);
  });
});
