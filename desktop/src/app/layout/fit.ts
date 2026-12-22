import { LIMITS, type Layout } from "./types";

/** With no height set, the timeline's share of a window up to 900 px high; a higher one gives the picture nine tenths of the rest. */
const TIMELINE_SHARE = 406 / 900;
export const timelineFor = (height: number) => Math.max(260, Math.round(TIMELINE_SHARE * Math.min(height, 900) + 0.1 * Math.max(0, height - 900)));

/** Fixed shell geometry, mirrored from tokens.css and EditorShell.module.css. */
export const SHELL = {
  pad: 8,
  gutter: 8,
  rail: 56,
  toolbar: 48,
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
  /** Rendered timeline height: the one the user set, or its share of the window. */
  timelineHeight: number;
  /** Ceiling on the timeline height so the viewer keeps LIMITS.viewer.minHeight. */
  timelineMax: number;
}

/**
 * Fit the preferred panel sizes into the window. When the window is too narrow, the left
 * panels give up width first, then the right ones, each down to its minimum, so the viewer keeps
 * LIMITS.viewer.minWidth. Below the minimums the grid overflows rather than hiding a panel.
 */
export function fitLayout({ width, height, layout, leftVisible, rightVisible }: FitInput): Fit {
  // rail | gutter | media | gutter | viewer | gutter | dock | pad
  const room = Math.max(0, width - SHELL.pad - SHELL.rail - 3 * SHELL.gutter - LIMITS.viewer.minWidth);
  let left = leftVisible ? layout.left.width : 0;
  let right = rightVisible ? layout.right.width : 0;
  const over = () => Math.max(0, left + right - room);
  if (leftVisible) left -= Math.min(over(), Math.max(0, left - LIMITS.left.min));
  if (rightVisible) right -= Math.min(over(), Math.max(0, right - LIMITS.right.min));
  const leftMax = Math.max(LIMITS.left.min, Math.min(LIMITS.left.max, room - right));
  const rightMax = Math.max(LIMITS.right.min, Math.min(LIMITS.right.max, room - left));

  // toolbar | viewer | gutter | timeline | pad
  const vroom = height - SHELL.toolbar - SHELL.gutter - SHELL.pad - LIMITS.viewer.minHeight;
  const timelineMax = Math.max(LIMITS.timeline.min, Math.min(LIMITS.timeline.max, vroom));
  const preferred = layout.timelineHeight ?? timelineFor(height);
  const timelineHeight = Math.min(preferred, timelineMax);
  return { left, right, leftMax, rightMax, timelineHeight, timelineMax };
}
