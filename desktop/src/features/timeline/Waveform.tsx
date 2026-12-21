import type { Frames, MediaAsset } from "../../domain/types";
import { barHeight, levelAt, usePeaks } from "../media/peaks";
import styles from "./Timeline.module.css";

const STEP = 3;
/** Least waveform worth drawing after the name; less than this and it goes behind the name instead. */
const MIN_WAVE = 40;
/** Gap at each end of the clip: 4 px (10D), 1 px on a clip too narrow to spare it. */
const waveInset = (width: number) => (width < 24 ? 1 : 4);

/**
 * Where a sound clip's name and waveform go. Short sound (decision 04): the name ellipsises while three
 * characters and "…" fit; below that only the waveform shows, across the clip. 10D: the waveform starts
 * 12 px after the name; when that would leave it less than MIN_WAVE (a long name on a short clip), it
 * spans the whole clip behind the name instead, so the name never pushes it out.
 */
export function soundLayout(width: number, nameW: number, chars: number): { nameHidden: boolean; waveStart: number } {
  const room = width - 16;
  const nameHidden = room < (nameW / Math.max(1, chars)) * 3 + 8;
  const afterName = Math.round(8 + Math.min(nameW, room) + 12);
  const behind = nameHidden || width - waveInset(width) - afterName < MIN_WAVE;
  return { nameHidden, waveStart: behind ? waveInset(width) : afterName };
}

/**
 * The clip's real sound level (barHeight: square root of the source's peak amplitude, before any gain) as a smooth filled envelope (10D, decision 02):
 * mirrored about the centre, 4 px in from the top and bottom, one point every 3 px
 * from `start` (after the name, or behind it on a short clip) to the clip's end inset. Peaks are decoded in
 * the background: nothing until they exist, and silence pinches to nothing. Never
 * a made-up shape.
 */
export function Waveform({
  asset,
  sourceIn,
  width,
  ppf,
  fps,
  height,
  start,
}: {
  asset: MediaAsset | undefined;
  sourceIn: Frames;
  width: number;
  ppf: number;
  fps: number;
  height: number;
  start: number;
}) {
  const peaks = usePeaks(asset, fps);
  const end = width - waveInset(width);
  const count = Math.max(0, Math.min(Math.floor((end - start) / STEP) + 1, 4000));
  if (!peaks || count < 2) return null;
  const offset = sourceIn * ppf;
  const secAt = (x: number) => (offset + x) / ppf / fps;
  const xs = Array.from({ length: count }, (_, i) => Math.min(end, start + i * STEP));
  const half = xs.map((x, i) => (i === 0 || i === count - 1 ? 0 : (barHeight(levelAt(peaks, secAt(x - STEP / 2), secAt(x + STEP / 2))) * (height - 8)) / 2));
  return (
    <svg className={styles.wave} width={width} height={height} aria-hidden data-wave="real">
      <path d={envelopePath(xs, half, height / 2)} />
    </svg>
  );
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
