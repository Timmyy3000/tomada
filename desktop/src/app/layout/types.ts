/**
 * Editor layout contract, shared by the splitter work and the docking/persistence work.
 * Layout is per user and lives apart from project edits: it never enters undo or the project file.
 *
 * Default (Tomada.fig 11L): Media on the left above the timeline, Agent and Properties
 * as tabs in one full-height right column, timeline height following the track count.
 */

export type PanelId = "media" | "agent" | "properties";
export type Side = "left" | "right";

/** One tab group. `active` is always one of `tabs`; `tabs` is never empty. */
export interface Stack {
  tabs: PanelId[];
  active: PanelId;
  /** Share of the column height, 0..1. Absent means split evenly with the other stacks. */
  share?: number;
}

export interface Column {
  /** Top to bottom. May be empty, in which case the column takes no space. */
  stacks: Stack[];
  /** Preferred width in CSS px. Kept while collapsed, so restore returns to it. */
  width: number;
  collapsed: boolean;
}

export interface Layout {
  version: 1;
  left: Column;
  right: Column;
  /** Preferred timeline height in CSS px; null follows the track count (the default). */
  timelineHeight: number | null;
  /** The user has set a column width: the widths stay as set. Absent, they follow the window (21F). */
  userSized?: true;
  /**
   * Panels taken off their tab strip by View or Hide. Each keeps its place in its stack and comes
   * back when shown again. A hidden panel's tab still shows while it is its stack's active tab.
   */
  hidden?: PanelId[];
}

export type ResizeTarget = "left" | "right" | "timeline";

/** Size limits in CSS px. Splitters clamp to these, and the shell shrinks further only when the window forces it. */
export const LIMITS = {
  left: { min: 200, max: 488 },
  right: { min: 280, max: 560 },
  // Decision 06: the timeline keeps its chosen height, never under 193 px.
  timeline: { min: 193, max: 640 },
  /** The viewer keeps at least this much so the picture and transport stay usable. */
  viewer: { minWidth: 320, minHeight: 200 },
} as const;

/**
 * Stack sizing (UX decision). A tab group's minimum height is the largest minimum of its tabs.
 * Splitting gives Media `mediaShare` of the room after the divider, and an existing Media stack
 * keeps it; other splits are even. Heights clamp toward these minimums when space is short.
 */
export const STACK = {
  minHeight: { media: 160, properties: 160, agent: 240 } as Record<PanelId, number>,
  /** The divider between two stacks, in CSS px. */
  divider: 8,
  mediaShare: 0.6,
} as const;

export const DEFAULT_LAYOUT: Layout = {
  version: 1,
  left: { stacks: [{ tabs: ["media"], active: "media" }], width: 240, collapsed: false },
  right: { stacks: [{ tabs: ["agent", "properties"], active: "agent" }], width: 320, collapsed: false },
  timelineHeight: null,
};

/**
 * 21F (341683178:3890): first-run column widths follow the window, clamp(min, vw, max); at 2000 px wide that is
 * Media 488 and Agent/Properties 466. A width the user sets is kept as it is.
 */
export const INITIAL_WIDTH = { left: { min: 300, vw: 0.244, max: 488 }, right: { min: 320, vw: 0.233, max: 466 } } as const;

/** DEFAULT_LAYOUT with 21F's widths for a window `viewportWidth` px wide. */
export function defaultLayout(viewportWidth: number): Layout {
  const width = (side: Side) => {
    const w = INITIAL_WIDTH[side];
    return Math.round(Math.min(w.max, Math.max(w.min, w.vw * viewportWidth)));
  };
  return { ...DEFAULT_LAYOUT, left: { ...DEFAULT_LAYOUT.left, width: width("left") }, right: { ...DEFAULT_LAYOUT.right, width: width("right") } };
}

/** Whether both widths are what some window gives on first run (21F), so no one has set them. */
export function firstRunWidths(left: number, right: number): boolean {
  for (let vw = 0; vw <= 4000; vw++) {
    const d = defaultLayout(vw);
    if (d.left.width === left && d.right.width === right) return true;
  }
  return false;
}
