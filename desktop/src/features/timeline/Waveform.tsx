import { memo, useCallback, useLayoutEffect, useMemo, useState } from "react";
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

/**
 * The part of the svg (its own x) that is on screen in the timeline scroller, or null to draw it all. Subscribes once
 * per element; `geometry` (anything that moves the svg in the scroller: its place, width and zoom) measures again.
 * A playhead tick changes none of it, so playback never re-subscribes or reads layout here (20ebb13 review).
 */
function useVisible(el: SVGSVGElement | null, geometry: readonly unknown[]): [number, number] | null {
  const [vis, setVis] = useState<[number, number] | null>(null);
  const scroller = el?.closest<HTMLElement>("[data-wave-viewport]") ?? null;
  const measure = useCallback(() => {
    if (!el || !scroller) return;
    const w = scroller.clientWidth;
    if (!w) return setVis(null);
    const left = scroller.getBoundingClientRect().left - el.getBoundingClientRect().left;
    // Whole tiles, a tile spare each side: re-renders only when a tile edge scrolls past.
    const a = (Math.floor(left / TILE) - 1) * TILE;
    const b = (Math.ceil((left + w) / TILE) + 1) * TILE;
    setVis((v) => (v && v[0] === a && v[1] === b ? v : [a, b]));
  }, [el, scroller]);
  useLayoutEffect(() => {
    if (!scroller) return;
    scroller.addEventListener("scroll", measure, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    ro?.observe(scroller);
    return () => {
      scroller.removeEventListener("scroll", measure);
      ro?.disconnect();
    };
  }, [scroller, measure]);
  useLayoutEffect(measure, [measure, ...geometry]);
  return vis;
}

/**
 * The clip's real sound level (barHeight: square root of the source's peak amplitude, before any gain) as a
 * filled envelope (10D, decision 02), mirrored about the middle of its band (`top` to the clip's bottom).
 * One point per CSS pixel, each the loudest sample in that pixel's time, joined by straight lines so the
 * gaps between words stay open. Only the columns on screen are drawn, from cached tiles. Peaks are decoded
 * in the background: nothing until they exist, and silence pinches to nothing. Never a made-up shape.
 * Memoised: its props are values, so a playhead tick in the timeline doesn't render it.
 */
export const Waveform = memo(function Waveform({
  asset,
  sourceIn,
  x,
  width,
  ppf,
  fps,
  height,
  top,
}: {
  asset: MediaAsset | undefined;
  sourceIn: Frames;
  /** The clip's left edge in the timeline, px: when it moves, what's on screen is measured again. */
  x: number;
  width: number;
  ppf: number;
  fps: number;
  height: number;
  top: number;
}) {
  const peaks = usePeaks(asset, fps);
  const [el, setEl] = useState<SVGSVGElement | null>(null);
  const vis = useVisible(el, [x, width, ppf, sourceIn]);
  const pps = ppf * fps;
  const offset = sourceIn * ppf;
  const from = Math.max(0, vis?.[0] ?? 0);
  const to = Math.min(width, vis?.[1] ?? width);
  const path = useMemo(() => {
    if (!peaks || to <= from) return null;
    const mid = (top + height) / 2;
    const scale = Math.max(0, (height - top) / 2 - BAND_PAD);
    // Column j covers source px [j, j + 1). The first and last columns are clipped to the trim, [lo, hi), and measured
    // over just that interval, so sound in a partial column at a cut still shows; each point sits at its interval's
    // centre. No forced zero at the ends: sound that starts at the cut shows at the cut.
    const lo = from + offset;
    const hi = to + offset;
    const xs: number[] = [];
    const half: number[] = [];
    let tile: Float32Array | null = null;
    let tileIndex = -1;
    for (let j = Math.floor(lo); j < hi; j++) {
      const a = Math.max(j, lo);
      const b = Math.min(j + 1, hi);
      let level: number;
      if (a > j || b < j + 1) level = barHeight(levelAt(peaks, a / pps, b / pps));
      else {
        const k = Math.floor(j / TILE);
        if (k !== tileIndex) {
          tile = waveTile(peaks, pps, k);
          tileIndex = k;
        }
        level = tile![j - k * TILE]!;
      }
      xs.push((a + b) / 2 - offset);
      half.push(level * scale);
    }
    if (xs.length === 0) return null;
    xs.unshift(from);
    half.unshift(half[0]!);
    xs.push(to);
    half.push(half[half.length - 1]!);
    return linePath(xs, half, mid);
  }, [peaks, pps, offset, from, to, top, height]);
  if (!peaks || width < 2) return null;
  return (
    <svg ref={setEl} className={styles.wave} width={width} height={height} aria-hidden data-wave="real">
      {path && <path d={path} />}
    </svg>
  );
});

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
