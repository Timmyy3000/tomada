import { memo, useMemo } from "react";
import { sourceAt } from "../../domain/speed";
import type { Clip, Frames, MediaAsset } from "../../domain/types";
import { barHeight, levelAt, usePeaks, type Peaks } from "../media/peaks";
import styles from "./Timeline.module.css";

/** A bar every so many px of source, and how wide it is. */
const PITCH = 3;
const BAR = 1.5;
/** Bars worked out and cached together. */
export const TILE = 512;
/** Tiles kept per decoded sound: 2 KB each. */
const MAX_TILES = 1000;
/** From a clip's edge to its name. */
const NAME_INSET = 8;
/** Where the waveform begins under the name's row, and at the clip's top without one; what stays free below it. */
const WAVE_TOP = 15;
const WAVE_PAD = 3;
/** Lanes lower than this have no name row: the waveform takes the full height, the name shows on hover and focus. */
const NAME_ROW_MIN_HEIGHT = 36;
/** Silence is a line of dots, half as high as this. */
const LEAST = 0.8;

/**
 * Where a sound clip's name and waveform go. The waveform always spans the whole clip, whatever the name's width. On
 * lanes 36 px and taller the name has its own row over it and ellipsises while three characters and "…" fit
 * (decision 04); otherwise it hides and the waveform takes the height.
 * `shortest`: the width of the name's first three characters and "…", as rendered.
 */
export function soundLayout(width: number, height: number, shortest: number): { nameHidden: boolean; waveTop: number } {
  const nameHidden = height < NAME_ROW_MIN_HEIGHT || width - 2 * NAME_INSET < shortest;
  return { nameHidden, waveTop: nameHidden ? WAVE_PAD : WAVE_TOP };
}

const tiles = new WeakMap<Peaks, Map<string, Float32Array>>();

/**
 * Heights (barHeight, 0..1) of the bars `index * TILE` up to the next tile, at `pps` px a second: each the loudest
 * sample in its own PITCH px of time, or -1 until something shows it: a short clip needs a few of them. Cached per decoded sound, zoom and tile, so scrolling reuses them and only a new
 * zoom works them out again.
 */
export function waveTile(peaks: Peaks, pps: number, index: number): Float32Array {
  let byKey = tiles.get(peaks);
  if (!byKey) tiles.set(peaks, (byKey = new Map()));
  const key = `${pps}:${index}`;
  let t = byKey.get(key);
  if (t) return t;
  t = new Float32Array(TILE).fill(-1);
  // ponytail: per-sound FIFO, not a global LRU; a long session of zooming many sounds holds MAX_TILES each.
  if (byKey.size >= MAX_TILES) byKey.delete(byKey.keys().next().value!);
  byKey.set(key, t);
  return t;
}

/**
 * The clip's real sound level (barHeight: square root of the source's peak amplitude, before any gain) as bars about the
 * middle of its band (`top` to WAVE_PAD above the clip's bottom), each the loudest sample in its time, so no short sound
 * is lost between them. They stand at fixed places of the source: trimming uncovers them, it doesn't move them. Only
 * those on screen are drawn, from cached tiles. Peaks are decoded in the background: nothing until they exist, and
 * silence is a line of dots. Never a made-up shape.
 * Memoised: its props are values, so a playhead tick in the timeline doesn't render it.
 */
export const Waveform = memo(function Waveform({
  asset,
  sourceIn,
  pace = 1,
  back = false,
  way,
  from: shownFrom = 0,
  to: shownTo = Infinity,
  width,
  ppf,
  fps,
  height,
  top,
}: {
  asset: MediaAsset | undefined;
  /** The earliest of the source it plays. */
  sourceIn: Frames;
  /** How fast it goes through it, and whether from the end. */
  pace?: number;
  back?: boolean;
  /** The clip, where its speed changes on the way: then it says what plays at each bar, and `pace` and `sourceIn` don't. */
  way?: Clip | undefined;
  /** The columns in view, px from the clip's left edge; all of them without. */
  from?: number;
  to?: number;
  width: number;
  ppf: number;
  fps: number;
  height: number;
  top: number;
}) {
  const peaks = usePeaks(asset, fps);
  const pps = (ppf * fps) / pace;
  // With another speed on the way the bars stand at fixed places of the film, counted from its first ramp: that one stays
  // where it is when the start is trimmed.
  const offset = way?.ramps ? -way.ramps[0]!.at * ppf : (sourceIn * ppf) / pace;
  // Backwards it is drawn forwards and turned round.
  const [left, right] = [Math.max(0, shownFrom), Math.min(width, shownTo)];
  const [from, to] = back ? [width - right, width - left] : [left, right];
  const path = useMemo(() => {
    if (!peaks || to <= from) return null;
    const mid = (top + height - WAVE_PAD) / 2;
    const most = Math.max(LEAST, mid - top - 1);
    // Bar j covers source px [j, j + 1) * PITCH. At the clip's ends (and where the view ends) it is measured over just the
    // part shown, so sound at a cut shows at the cut; a sliver too thin for a bar of its own goes to its neighbour.
    const loudest = (a: number, b: number) => {
      if (!way) return barHeight(levelAt(peaks, a / pps, b / pps));
      const [x, y] = [a, b].map((at) => sourceAt(way, (at - offset) / ppf) / fps) as [number, number];
      return barHeight(levelAt(peaks, x, y));
    };
    const lo = from + offset;
    const hi = to + offset;
    const first = Math.floor(lo / PITCH);
    const last = Math.ceil(hi / PITCH) - 1;
    let d = "";
    let tile: Float32Array | null = null;
    let tileIndex = -1;
    for (let j = first; j <= last; j++) {
      let a = Math.max(j * PITCH, lo);
      let b = Math.min((j + 1) * PITCH, hi);
      if (j === first && b - a < BAR && last > first) continue;
      if (j === last && b - a < BAR && last > first) continue;
      if (j === first + 1 && a - lo < BAR) a = lo;
      if (j === last - 1 && hi - b < BAR) b = hi;
      let level: number;
      // Those of `way` are of this clip alone, and not worth keeping.
      if (way || a !== j * PITCH || b !== (j + 1) * PITCH) level = loudest(a, b);
      else {
        const k = Math.floor(j / TILE);
        if (k !== tileIndex) {
          tile = waveTile(peaks, pps, k);
          tileIndex = k;
        }
        const c = j - k * TILE;
        level = tile![c]!;
        if (level < 0) level = tile![c] = loudest(a, b);
      }
      // Its place on the grid, but whole inside the clip.
      const x = Math.min(Math.max((j + 0.5) * PITCH - offset, from + BAR / 2), to - BAR / 2);
      const half = Math.max(LEAST, level * most);
      d += `M${r(x)} ${r(mid - half)}V${r(mid + half)}`;
    }
    return d;
  }, [peaks, pps, offset, from, to, top, height, way, ppf, fps]);
  if (!peaks || width < 2) return null;
  return (
    <svg className={styles.wave} width={width} height={height} style={back ? { transform: "scaleX(-1)" } : undefined} aria-hidden data-wave="real">
      {path && <path d={path} />}
    </svg>
  );
});

const r = (v: number) => Math.round(v * 100) / 100;

/** A closed path through (x, mid − h) left to right and back along (x, mid + h), smoothed with midpoint curves. */
export function envelopePath(xs: number[], half: number[], mid: number): string {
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
