import type { Frames } from "../../domain/types";

/** The track heads. The lanes begin here and end 10 px before the panel's edge. */
export const TRACK_AREA_LEFT = 76;
/** With the mixer in them, as far as the lanes keep some room. */
export const mixerHeads = (panelWidth: number) => Math.min(332, Math.max(150, panelWidth - 240));
/** The ruler's band under the 42 px toolbar: 24 px of it, and 4 to the first row. */
export const RULER_HEIGHT = 28;
export const TRACK_AREA_RIGHT_INSET = 10;
/** What a ruler's label needs after its mark, with the time area's right inset to help. */
export const LABEL = 18;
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

export function timelineScale(panelWidth: number, duration: Frames, zoom: number, fps: number, heads = TRACK_AREA_LEFT): TimelineScale {
  // Whole pixels, rounded down: a fractional panel width (125% scaling, a docked
  // split) must never make the content a fraction wider than the scroller, or the
  // scroller overflows by under a pixel and its scrollbars toggle during playback.
  const width = Math.floor(panelWidth || DEFAULT_PANEL_WIDTH);
  const usable = Math.max(120, width - heads - TRACK_AREA_RIGHT_INSET);
  // Fit ends the time area at the end of the cut, however short (item 31); at
  // least 1 s so a one-frame cut isn't absurdly zoomed. An empty timeline shows 60 s, and the whole of its last label.
  const fitFrames = duration > 0 ? Math.max(duration, Math.round(fps)) : Math.round((fps * 60 * usable) / (usable - LABEL));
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

/** Major (labelled) and minor tick steps in seconds, down to single frames: times at least 70 px apart, those to the frame 150, marks 4. */
export function rulerSteps(pxPerSecond: number, fps: number): { major: number; minor: number } {
  const steps: [number, number][] = [
    ...[1, 2, 5, 10].filter((n) => n < fps).map((n): [number, number] => [n / fps, n]),
    [1, 4], [2, 4], [5, 5], [10, 5], [15, 3], [30, 3], [60, 4], [120, 4], [300, 5], [600, 5],
  ];
  const [major, parts] = steps.find(([s]) => s * pxPerSecond >= (s < 1 ? 150 : 70)) ?? steps.at(-1)!;
  return { major, minor: (major / parts) * pxPerSecond >= 4 ? major / parts : major };
}

/** Zoom slider works in log2 space so each step feels the same. */
export const zoomToSlider = (zoom: number) => Math.log2(Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM));
export const sliderToZoom = (v: number) => Math.min(Math.max(2 ** v, MIN_ZOOM), MAX_ZOOM);

/**
 * Scroll after a zoom (decision 11): a pointer zoom keeps the time under the
 * pointer where it was; otherwise a visible playhead stays put on screen, and
 * with the playhead out of view the left edge keeps its time.
 */
export function scrollForZoom(opts: {
  frame: Frames;
  prevPxPerFrame: number;
  nextPxPerFrame: number;
  prevScroll: number;
  viewport: number;
  contentWidth: number;
  /** Ctrl/Cmd+wheel: the pointer's x inside the visible time area. */
  pointer?: number | undefined;
}): number {
  const { frame, prevPxPerFrame, nextPxPerFrame, prevScroll, viewport, contentWidth, pointer } = opts;
  const max = Math.max(0, contentWidth - viewport);
  const clamp = (v: number) => Math.min(Math.max(v, 0), max);
  if (pointer !== undefined && pointer >= 0 && pointer <= viewport) return clamp(((prevScroll + pointer) / prevPxPerFrame) * nextPxPerFrame - pointer);
  const offset = frame * prevPxPerFrame - prevScroll;
  if (offset >= 0 && offset <= viewport) return clamp(frame * nextPxPerFrame - offset);
  return clamp((prevScroll / prevPxPerFrame) * nextPxPerFrame);
}

/**
 * Label offset from its tick: on it, 10 px past the playhead when the cap
 * would cover it, and the last label no nearer to the end than it has room.
 */
export function tickLabelLeft(tickX: number, playheadX: number, end: number): number {
  let left = Math.abs(playheadX - tickX) < 10 ? playheadX - tickX + 10 : 0;
  if (tickX + left + LABEL > end) left = end - LABEL - tickX;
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

/** How tall the rows can be made, times their usual height: slim ones still hold their buttons, tall ones a picture strip. */
export const ROW_SCALE = { min: 0.5, max: 4 };
const LEAST_ROW = 20;
/** A row's height at a scale. */
export const tallRow = (usual: number, scale: number) => Math.max(LEAST_ROW, Math.round(usual * scale));
/** The scale at which rows of these usual heights fill `room` px, as near as whole px allow without going over. */
export function fitRows(usual: readonly number[], room: number): number {
  const tall = (scale: number) => usual.reduce((sum, h) => sum + tallRow(h, scale), 0);
  let [low, high] = [ROW_SCALE.min, ROW_SCALE.max];
  if (!usual.length || tall(low) >= room) return usual.length ? low : 1;
  if (tall(high) <= room) return high;
  while (high - low > 0.005) {
    const mid = (low + high) / 2;
    if (tall(mid) <= room) low = mid;
    else high = mid;
  }
  return low;
}

/** Where to scroll so that [from, to) shows, with `pad` around it: no further than it takes, and not at all when it does. */
export function scrollTo(at: number, size: number, from: number, to: number, pad: number): number {
  if (from - pad < at) return Math.max(0, from - pad);
  return to + pad > at + size ? Math.max(0, Math.min(from - pad, to + pad - size)) : at;
}
