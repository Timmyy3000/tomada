import { useMemo } from "react";
import { ChevronRight } from "lucide-react";
import type { Sequence } from "../../domain/types";
import { rowKind } from "../timeline/editMath";
import { timeToX } from "../timeline/timelineMath";
import { inView, type Viewport } from "../timeline/viewport";
import timeline from "../timeline/Timeline.module.css";
import styles from "./Mixer.module.css";

/** Its height, and the gap under it. */
export const PICTURE_FOLD = 26;
export const PICTURE_FOLD_GAP = 8;

/** While the mixer is open every picture track is one row, that opens: enough to see where the picture changes. */
export function PictureFold({ seq, top, ppf, width, headerWidth, view, open, onToggle }: { seq: Sequence; top: number; ppf: number; width: number; headerWidth: number; view: Viewport; open: boolean; onToggle: () => void }) {
  const pictures = seq.tracks.filter((t) => rowKind(t) === "picture");
  // Where there is a picture on any of them: clips that overlap are one, those that only touch are not.
  const spans = useMemo(() => {
    const on = new Set(pictures.map((t) => t.id));
    const out: { start: number; end: number }[] = [];
    for (const c of seq.clips.filter((c) => on.has(c.trackId)).sort((a, b) => a.start - b.start)) {
      const last = out.at(-1);
      if (last && c.start < last.end) last.end = Math.max(last.end, c.start + c.duration);
      else out.push({ start: c.start, end: c.start + c.duration });
    }
    return out;
  }, [seq.clips, seq.tracks]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className={timeline.row} style={{ top, height: PICTURE_FOLD }}>
      <div className={timeline.header} style={{ height: PICTURE_FOLD, width: headerWidth }}>
        <button type="button" className={`${timeline.arrow} ${styles.fold}`} aria-expanded={open} onClick={onToggle}>
          <ChevronRight size={13} aria-hidden />
          Picture, {pictures.length === 1 ? "1 track" : `${pictures.length} tracks`}
        </button>
      </div>
      <div className={timeline.lane} style={{ left: headerWidth, width }}>
        {inView(spans, view, (s) => [timeToX(s.start, ppf), timeToX(s.end, ppf)]).map((s) => (
          <span key={s.start} className={styles.picture} style={{ left: timeToX(s.start, ppf), width: Math.max(2, timeToX(s.end - s.start, ppf) - 2) }} aria-hidden />
        ))}
      </div>
    </div>
  );
}
