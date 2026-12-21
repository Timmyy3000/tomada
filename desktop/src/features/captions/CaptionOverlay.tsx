import type { CSSProperties } from "react";
import { cueAt, styleOf } from "../../domain/captions";
import type { Frames, Sequence } from "../../domain/types";
import styles from "./CaptionOverlay.module.css";

/**
 * 18C/18F: the caption under the playhead, drawn over the picture in its style. Sizes are project pixels, so they
 * scale with the frame box (100cqw is its width) and sit where the export puts them.
 */
export function CaptionOverlay({ seq, frame }: { seq: Sequence; frame: Frames }) {
  const track = seq.captions;
  const cue = track && !track.hidden ? cueAt(seq, frame) : undefined;
  if (!track || !cue) return null;
  const s = styleOf(track, cue);
  const px = (n: number) => `calc(${n / seq.frame.width} * 100cqw)`;
  return (
    <div className={styles.place} data-position={s.position} style={{ "--cap-pad": px(seq.frame.height * 0.08) } as CSSProperties} data-testid="viewer-caption">
      <span
        className={styles.text}
        data-background={s.background}
        style={{ fontFamily: `"${s.font}", var(--font-sans)`, fontWeight: s.weight, fontSize: px(s.size) }}
      >
        {cue.text}
      </span>
    </div>
  );
}
