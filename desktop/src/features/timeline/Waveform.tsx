import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { Frames, MediaAsset } from "../../domain/types";
import { barHeight, levelAt, usePeaks, type Peaks } from "../media/peaks";
import styles from "./Timeline.module.css";

/** Columns of waveform worked out and cached together. */
export const TILE = 512;
/** Tiles kept per decoded sound: 2 KB each. */
const MAX_TILES = 1000;
/** The name's own top row (10D): 14 px of 12 px type, 6 px in from the left. The waveform fills the height below. */
export const NAME_ROW = 14;
const NAME_INSET = 6;
/** Lanes lower than this have no name row: the waveform takes the full height, the name shows on hover and focus. */
export const NAME_ROW_MIN_HEIGHT = 36;
/** Gap between the wave band and the loudest peak, top and bottom (10D frames: 2 px). */
const BAND_PAD = 2;

/**
 * Where a sound clip's name and waveform go (10D full-width sound). The waveform always spans the whole clip, left
 * edge to right edge, whatever the name's width. On lanes 36 px and taller the name sits on its own 14 px top row and
 * ellipsises while three characters and "…" fit (decision 04); otherwise it hides and the waveform takes the height.
 */
/** `shortest`: the width of the name's first three characters and "…", as rendered. */
export function soundLayout(width: number, height: number, shortest: number): { nameHidden: boolean; waveTop: number } {
  const nameHidden = height < NAME_ROW_MIN_HEIGHT || width - 2 * NAME_INSET < shortest;
  return { nameHidden, waveTop: nameHidden ? 0 : NAME_ROW };
}

const tiles = new WeakMap<Peaks, Map<string, Float32Array>>();

/**
 * Bar heights (barHeight, 0..1) for source pixel columns `index * TILE` up to the next tile, at `pps` px a
 * second: each column the loudest sample in its own 1 px of time. Cached per decoded sound, zoom and tile, so
 * scrolling reuses them and only a new zoom works them out again.
 */
export function waveTile(peaks: Peaks, pps: number, index: number): Float32Array {
  let byKey = tiles.get(peaks);
  if (!byKey) tiles.set(peaks, (byKey = new Map()));
  const key = `${pps}:${index}`;
  let t = byKey.get(key);
  if (t) return t;
  t = new Float32Array(TILE);
  for (let c = 0; c < TILE; c++) {
    const j = index * TILE + c;
    t[c] = barHeight(levelAt(peaks, j / pps, (j + 1) / pps));
  }
  // ponytail: per-sound FIFO, not a global LRU; a long session of zooming many sounds holds MAX_TILES each.
  if (byKey.size >= MAX_TILES) byKey.delete(byKey.keys().next().value!);
  byKey.set(key, t);
  return t;
}

/** The part of the svg (its own x) that is on screen in the timeline scroller, or null to draw it all. */
function useVisible(ref: RefObject<SVGSVGElement | null>): [number, number] | null {
  const [vis, setVis] = useState<[number, number] | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    const scroller = el?.closest<HTMLElement>("[data-wave-viewport]");
    if (!el || !scroller) return;
    const update = () => {
      const w = scroller.clientWidth;
      if (!w) return setVis(null);
      const left = scroller.getBoundingClientRect().left - el.getBoundingClientRect().left;
      // Whole tiles, a tile spare each side: re-renders only when a tile edge scrolls past.
      const a = (Math.floor(left / TILE) - 1) * TILE;
      const b = (Math.ceil((left + w) / TILE) + 1) * TILE;
      setVis((v) => (v && v[0] === a && v[1] === b ? v : [a, b]));
    };
    update();
    scroller.addEventListener("scroll", update, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    ro?.observe(scroller);
    return () => {
      scroller.removeEventListener("scroll", update);
      ro?.disconnect();
    };
  });
  return vis;
}

/**
 * The clip's real sound level (barHeight: square root of the source's peak amplitude, before any gain) as a
 * filled envelope (10D, decision 02), mirrored about the middle of its band (`top` to the clip's bottom).
 * One point per CSS pixel, each the loudest sample in that pixel's time, joined by straight lines so the
 * gaps between words stay open. Only the columns on screen are drawn, from cached tiles. Peaks are decoded
 * in the background: nothing until they exist, and silence pinches to nothing. Never a made-up shape.
 */
export function Waveform({
  asset,
  sourceIn,
  width,
  ppf,
  fps,
  height,
  top,
}: {
  asset: MediaAsset | undefined;
  sourceIn: Frames;
  width: number;
  ppf: number;
  fps: number;
  height: number;
  top: number;
}) {
  const peaks = usePeaks(asset, fps);
  const ref = useRef<SVGSVGElement>(null);
  const vis = useVisible(ref);
  const start = 0;
  const end = width;
  if (!peaks || end - start < 2) return null;
  const pps = ppf * fps;
  const offset = sourceIn * ppf;
  const from = Math.max(start, vis?.[0] ?? start);
  const to = Math.min(end, vis?.[1] ?? end);
  const bottom = height;
  const mid = (top + bottom) / 2;
  const scale = Math.max(0, (bottom - top) / 2 - BAND_PAD);
  // Column j covers source px [j, j + 1), drawn at its centre j + 0.5 - offset; the first and last columns reach the
  // clip's edges. No forced zero at the ends: sound that starts at the cut shows at the cut.
  const xs: number[] = [];
  const half: number[] = [];
  if (to > from) {
    let tile: Float32Array | null = null;
    let tileIndex = -1;
    for (let j = Math.ceil(from + offset - 0.5); j + 0.5 - offset < to; j++) {
      if (j < 0) continue;
      const k = Math.floor(j / TILE);
      if (k !== tileIndex) {
        tile = waveTile(peaks, pps, k);
        tileIndex = k;
      }
      xs.push(j + 0.5 - offset);
      half.push(tile![j - k * TILE]! * scale);
    }
    if (xs.length > 0) {
      xs.unshift(from);
      half.unshift(half[0]!);
      xs.push(to);
      half.push(half[half.length - 1]!);
    }
  }
  return (
    <svg ref={ref} className={styles.wave} width={width} height={height} aria-hidden data-wave="real">
      {xs.length > 2 && <path d={linePath(xs, half, mid)} />}
    </svg>
  );
}

/** A closed path along (x, mid − h) left to right and back along (x, mid + h), in straight segments. */
export function linePath(xs: number[], half: number[], mid: number): string {
  const r = (v: number) => Math.round(v * 100) / 100;
  let d = `M${r(xs[0]!)} ${r(mid - half[0]!)}`;
  for (let i = 1; i < xs.length; i++) d += `L${r(xs[i]!)} ${r(mid - half[i]!)}`;
  for (let i = xs.length - 1; i >= 0; i--) d += `L${r(xs[i]!)} ${r(mid + half[i]!)}`;
  return `${d}Z`;
}

/** A closed path through (x, mid − h) left to right and back along (x, mid + h), smoothed with midpoint curves. */
export function envelopePath(xs: number[], half: number[], mid: number): string {
  const r = (v: number) => Math.round(v * 100) / 100;
  const side = (sign: 1 | -1, order: number[]) => {
    let d = "";
    for (let k = 1; k < order.length; k++) {
      const a = order[k - 1]!;
      const b = order[k]!;
      const mx = (xs[a]! + xs[b]!) / 2;
      const my = (mid + sign * half[a]! + mid + sign * half[b]!) / 2;
      d += ` Q${r(xs[a]!)} ${r(mid + sign * half[a]!)} ${r(mx)} ${r(my)}`;
    }
    const last = order[order.length - 1]!;
    return `${d} L${r(xs[last]!)} ${r(mid + sign * half[last]!)}`;
  };
  const idx = xs.map((_, i) => i);
  return `M${r(xs[0]!)} ${r(mid)}${side(-1, idx)}${side(1, [...idx].reverse())} Z`;
}
