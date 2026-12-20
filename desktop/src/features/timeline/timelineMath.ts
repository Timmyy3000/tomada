import type { Frames } from "../../domain/types";

/**
 * Timeline geometry (design 10C / 13). The time area starts after the 114 px
 * header column (icon and reference on the left, controls right-aligned toward
 * the lane) and stops 20 px before the right edge, so in Fit the whole cut ends
 * just inside the panel. 114 px is measured from the design frame.
 */
export const TRACK_AREA_LEFT = 114;
/** Ruler band under the toolbar, measured from the design: labels 3 px in, ticks to 23, rows from 28. */
export const RULER_HEIGHT = 28;
export const TRACK_AREA_RIGHT_INSET = 20;
/** Panel width used before layout is measured (and in jsdom). */
export const DEFAULT_PANEL_WIDTH = 1096;
export const MIN_ZOOM = 1;
export const MAX_ZOOM = 64;

export interface TimelineScale {
  /** Width of the visible time area at the current panel size. */
  usable: number;
  /** Width of the whole scrollable time area (usable × zoom). */
  contentWidth: number;
  pxPerFrame: number;
  /** Frames that fit in the time area at zoom 1. */
  fitFrames: Frames;
}

export function timelineScale(panelWidth: number, duration: Frames, zoom: number, fps: number): TimelineScale {
  // Whole pixels, rounded down: a fractional panel width (125% scaling, a docked
  // split) must never make the content a fraction wider than the scroller, or the
  // scroller overflows by under a pixel and its scrollbars toggle during playback.
  const width = Math.floor(panelWidth || DEFAULT_PANEL_WIDTH);
  const usable = Math.max(120, width - TRACK_AREA_LEFT - TRACK_AREA_RIGHT_INSET);
  // An empty or very short cut still gets a readable 10 s ruler.
  const fitFrames = Math.max(duration, Math.round(fps * 10));
  const z = Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM);
  const contentWidth = Math.floor(usable * z);
  return { usable, contentWidth, pxPerFrame: contentWidth / fitFrames, fitFrames };
}

/** x offset inside the time area (0 = start of the cut). */
export const timeToX = (frame: Frames, pxPerFrame: number): number => frame * pxPerFrame;

/** Nearest frame for an x offset inside the time area, clamped to [0, max]. */
export function xToTime(x: number, pxPerFrame: number, max: Frames): Frames {
  if (pxPerFrame <= 0) return 0;
  return Math.min(Math.max(Math.round(x / pxPerFrame), 0), Math.max(0, max));
}

/** Snap threshold: 8 px expressed in frames (at least one frame). */
export const snapThresholdFrames = (pxPerFrame: number, px = 8): Frames => Math.max(1, Math.ceil(px / Math.max(pxPerFrame, 1e-6)));

/** Major (labelled) and minor tick steps in seconds. 4 s / 1 s at Fit on a 32 s cut. */
export function rulerSteps(pxPerSecond: number): { major: number; minor: number } {
  const steps = [0.5, 1, 2, 4, 5, 10, 15, 30, 60, 120, 300, 600];
  const major = steps.find((s) => s * pxPerSecond >= 100) ?? 600;
  const div = major === 4 || major === 60 || major === 120 ? 4 : major >= 5 && major % 5 === 0 ? 5 : 2;
  const minor = major / div;
  return { major, minor: minor * pxPerSecond >= 6 ? minor : major };
}

/** Zoom slider works in log2 space so each step feels the same. */
export const zoomToSlider = (zoom: number) => Math.log2(Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM));
export const sliderToZoom = (v: number) => Math.min(Math.max(2 ** v, MIN_ZOOM), MAX_ZOOM);

/**
 * Scroll position that keeps the playhead where it was on screen after a zoom,
 * or centres it when it was out of view.
 */
export function scrollForZoom(opts: {
  frame: Frames;
  prevPxPerFrame: number;
  nextPxPerFrame: number;
  prevScroll: number;
  viewport: number;
  contentWidth: number;
}): number {
  const { frame, prevPxPerFrame, nextPxPerFrame, prevScroll, viewport, contentWidth } = opts;
  const offset = frame * prevPxPerFrame - prevScroll;
  const keep = offset >= 0 && offset <= viewport ? offset : viewport / 2;
  const max = Math.max(0, contentWidth - viewport);
  return Math.min(Math.max(frame * nextPxPerFrame - keep, 0), max);
}
