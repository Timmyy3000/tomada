import type { Frames } from "../../domain/types";

/**
 * Timeline geometry (design 10D, redline v2). Headers occupy x 6–106 and beds
 * start at 112. Beds stop 8 px before the right edge (W − 120): at Fit the cut
 * ends there, leaving a small grab margin after the last clip (feedback item 31;
 * 10D drew 20 px).
 */
export const TRACK_AREA_LEFT = 112;
/** Ruler band under the 37 px toolbar: labels at its top, ticks from y 14, rows from 26. */
export const RULER_HEIGHT = 26;
export const TRACK_AREA_RIGHT_INSET = 8;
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
  // Fit ends the time area at the end of the cut, however short (item 31); at
  // least 1 s so a one-frame cut isn't absurdly zoomed. An empty timeline shows 60 s (10D empty).
  const fitFrames = duration > 0 ? Math.max(duration, Math.round(fps)) : Math.round(fps * 60);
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

/** Major (labelled) and minor tick steps in seconds. 4 s / 1 s at Fit on a 32 s cut, 10 s / 5 s on an empty 60 s ruler. */
export function rulerSteps(pxPerSecond: number): { major: number; minor: number } {
  const steps = [0.5, 1, 2, 4, 5, 10, 15, 30, 60, 120, 300, 600];
  const major = steps.find((s) => s * pxPerSecond >= 100) ?? 600;
  // 10 s majors get 5 s minors (10D empty); 4 s majors get 1 s (10D populated).
  const div = major === 4 || major === 60 || major === 120 ? 4 : major === 10 ? 2 : major >= 5 && major % 5 === 0 ? 5 : 2;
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

/**
 * Label offset from its tick (10D): 4 px right of the tick, 10 px past the
 * playhead when the cap would cover it, and the last label starts 34 px before
 * the end of the time area.
 */
export function tickLabelLeft(tickX: number, playheadX: number, end: number): number {
  let left = Math.abs(playheadX - tickX) < 10 ? playheadX - tickX + 10 : 4;
  if (tickX + left + 34 > end) left = end - 34 - tickX;
  return left;
}

/**
 * Width of each invisible trim zone at a clip's edges: 6 px, at most a third
 * of the clip so the middle always selects and moves it, and none under 12 px,
 * where the whole clip is the body.
 */
export function trimZoneWidth(clipWidth: number): number {
  return clipWidth < 12 ? 0 : Math.min(6, Math.floor(clipWidth / 3));
}
