import { LIMITS, type Layout } from "./types";

/** 21F: with no height set, the upper panes take 51% of the window and the timeline the rest, at least 260 px. */
export const UPPER_SHARE = 0.51;
export const TIMELINE_KEEP = 260;

/** Fixed shell geometry (11L), mirrored from tokens.css and EditorShell.module.css. */
export const SHELL = {
  pad: 8,
  gutter: 8,
  rail: 44,
  toolbar: 56,
} as const;

export interface FitInput {
  width: number;
  height: number;
  layout: Layout;
  /** Media column visible: the Media rail tool is active and the left column is not collapsed. */
  leftVisible: boolean;
  rightVisible: boolean;
}

export interface Fit {
  /** Rendered widths; 0 when the column is hidden. The stored preferences are untouched. */
  left: number;
  right: number;
  /** Largest width each side may take while the other keeps its rendered width, for splitter clamping. */
  leftMax: number;
  rightMax: number;
  /** Rendered timeline height: the one the user set, or 21F's share of the window. */
  timelineHeight: number;
  /** Ceiling on the timeline height so the viewer keeps LIMITS.viewer.minHeight. */
  timelineMax: number;
}

/**
 * Fit the preferred panel sizes into the window. When the window is too narrow, both side
 * panels give up width in proportion to how far each sits above its minimum, so the viewer keeps
 * LIMITS.viewer.minWidth. Below the minimums the grid overflows rather than hiding a panel.
 */
export function fitLayout({ width, height, layout, leftVisible, rightVisible }: FitInput): Fit {
  // pad | rail | gutter | media | gutter | viewer | gutter | dock | pad
  const room = Math.max(0, width - 2 * SHELL.pad - SHELL.rail - 3 * SHELL.gutter - LIMITS.viewer.minWidth);
  let left = leftVisible ? layout.left.width : 0;
  let right = rightVisible ? layout.right.width : 0;
  const over = left + right - room;
  if (over > 0) {
    const slackL = leftVisible ? Math.max(0, left - LIMITS.left.min) : 0;
    const slackR = rightVisible ? Math.max(0, right - LIMITS.right.min) : 0;
    const slack = slackL + slackR;
    if (slack > 0) {
      const take = Math.min(over, slack);
      const fromL = Math.round((take * slackL) / slack);
      left -= fromL;
      right -= take - fromL;
    }
  }
  const leftMax = Math.max(LIMITS.left.min, Math.min(LIMITS.left.max, room - right));
  const rightMax = Math.max(LIMITS.right.min, Math.min(LIMITS.right.max, room - left));

  // pad-less top | toolbar | gutter | viewer | gutter | timeline | pad
  const vroom = height - SHELL.toolbar - 2 * SHELL.gutter - SHELL.pad - LIMITS.viewer.minHeight;
  const timelineMax = Math.max(LIMITS.timeline.min, Math.min(LIMITS.timeline.max, vroom));
  const below = height - SHELL.toolbar - 2 * SHELL.gutter - SHELL.pad - Math.round(UPPER_SHARE * height);
  const preferred = layout.timelineHeight ?? Math.max(TIMELINE_KEEP, below);
  const timelineHeight = Math.min(preferred, timelineMax);
  return { left, right, leftMax, rightMax, timelineHeight, timelineMax };
}
