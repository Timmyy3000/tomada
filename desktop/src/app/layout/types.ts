/**
 * Editor layout contract, shared by the splitter work and the docking/persistence work.
 * Layout is per user and lives apart from project edits: it never enters undo or the project file.
 *
 * Default: Media on the left above the timeline, Agent and Properties
 * as tabs in one full-height right column, timeline height following the track count.
 */

/** History is in the layout only while it is open; the others always are, shown or not. */
export type PanelId = "media" | "agent" | "properties" | "history";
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
  left: { min: 208, max: 488 },
  right: { min: 328, max: 560 },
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
  minHeight: { media: 160, properties: 160, agent: 240, history: 160 } as Record<PanelId, number>,
  /** The divider between two stacks, in CSS px. */
  divider: 8,
  mediaShare: 0.6,
} as const;

export const DEFAULT_LAYOUT: Layout = {
  version: 1,
  left: { stacks: [{ tabs: ["media"], active: "media" }], width: 264, collapsed: false },
  right: { stacks: [{ tabs: ["agent", "properties"], active: "agent" }], width: 428, collapsed: false },
  timelineHeight: null,
};

/**
 * First-run column widths: 264 and 428 px in a 1440 px window, growing to 384 and 460 at 1920. In a narrower one the
 * left column gives way first, down to 208, then the right one, down to 328, and only then the viewer's 660 px. A width
 * the user sets is kept as it is.
 */
const first = (min: number, max: number, vw: number, more: number) => (width: number) => Math.round(Math.min(max, Math.max(min, vw * width + more)));
const [wideLeft, wideRight] = [first(264, 384, 0.25, -96), first(428, 460, 1 / 15, 332)];
const [narrowLeft, narrowRight] = [first(LIMITS.left.min, 264, 1, -1176), first(LIMITS.right.min, 428, 1, -956)];
const FIRST = { left: (vw: number) => (vw < 1440 ? narrowLeft : wideLeft)(vw), right: (vw: number) => (vw < 1440 ? narrowRight : wideRight)(vw) };
/** What they were until 0.2.0. A layout saved with these was never touched, and gets today's. */
const FIRST_020 = { left: first(300, 488, 0.244, 0), right: first(320, 466, 0.233, 0) };

/** DEFAULT_LAYOUT with the first-run widths for a window `viewportWidth` px wide. */
export function defaultLayout(viewportWidth: number): Layout {
  return { ...DEFAULT_LAYOUT, left: { ...DEFAULT_LAYOUT.left, width: FIRST.left(viewportWidth) }, right: { ...DEFAULT_LAYOUT.right, width: FIRST.right(viewportWidth) } };
}

/** Whether both widths are what some window gives on first run, now or until 0.2.0, so no one has set them. */
export function firstRunWidths(left: number, right: number): boolean {
  for (let vw = 0; vw <= 4000; vw++) if ([FIRST, FIRST_020].some((f) => f.left(vw) === left && f.right(vw) === right)) return true;
  return false;
}
