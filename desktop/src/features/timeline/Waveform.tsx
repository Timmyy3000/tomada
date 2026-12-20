import type { Frames, MediaAsset } from "../../domain/types";
import { barHeight, levelAt, usePeaks } from "../media/peaks";
import styles from "./Timeline.module.css";

const STEP = 3;
const H = 20;

/**
 * The clip's real sound level in dB, one bar every 3 px, from peaks decoded in the
 * background. Nothing until they exist, and nothing for silence: never a
 * made-up shape.
 */
export function Waveform({ asset, sourceIn, width, ppf, fps }: { asset: MediaAsset | undefined; sourceIn: Frames; width: number; ppf: number; fps: number }) {
  const peaks = usePeaks(asset);
  if (!peaks) return <span className={styles.waveEmpty} aria-hidden />;
  const offset = sourceIn * ppf;
  const first = Math.floor(offset / STEP);
  const count = Math.min(Math.ceil(width / STEP) + 1, 4000);
  const shift = first * STEP - offset;
  const secAt = (px: number) => px / ppf / fps;
  const lines = [];
  for (let i = 0; i < count; i++) {
    const n = first + i;
    const v = barHeight(levelAt(peaks, secAt(n * STEP), secAt((n + 1) * STEP)));
    if (v <= 0) continue;
    const half = Math.max(0.5, (v * H) / 2 - 1);
    const x = shift + i * STEP + 1.5;
    lines.push(<line key={n} x1={x} x2={x} y1={H / 2 - half} y2={H / 2 + half} />);
  }
  return (
    <svg className={styles.wave} width={width} height={H} aria-hidden data-wave="real">
      {lines}
    </svg>
  );
}
