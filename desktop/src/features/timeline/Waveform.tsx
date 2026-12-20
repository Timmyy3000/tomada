import type { Frames, MediaAsset } from "../../domain/types";
import { barHeight, levelAt, usePeaks } from "../media/peaks";
import styles from "./Timeline.module.css";

const STEP = 3;

/**
 * The clip's real sound level in dB as a smooth filled envelope (10D, decision 02):
 * mirrored about the centre, 4 px in from the top and bottom, one point every 3 px
 * from `start` (after the name) to 4 px before the clip's end. Peaks are decoded in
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
  const end = width - 4;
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
