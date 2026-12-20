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
}

export type ResizeTarget = "left" | "right" | "timeline";

/** Size limits in CSS px. Splitters clamp to these, and the shell shrinks further only when the window forces it. */
export const LIMITS = {
  left: { min: 200, max: 480 },
  right: { min: 280, max: 560 },
  timeline: { min: 120, max: 640 },
  /** The viewer keeps at least this much so the picture and transport stay usable. */
  viewer: { minWidth: 320, minHeight: 200 },
} as const;

/**
 * Stack sizing (UX decision). A tab group's minimum height is the largest minimum of its tabs.
 * Splitting gives Media `mediaShare` of the room after the divider, and an existing Media stack
 * keeps it; other splits are even. Heights clamp toward these minimums when space is short.
 */
export const STACK = {
  /** Media: its header (92) plus two grid rows (180) and the gap (8), from UX's Media grid frames. */
  minHeight: { media: 280, properties: 160, agent: 240 } as Record<PanelId, number>,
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
