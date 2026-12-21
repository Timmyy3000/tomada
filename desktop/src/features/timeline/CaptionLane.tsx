import { useEffect, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Captions, Eye, EyeOff, Lock } from "lucide-react";
import { IconButton } from "../../components/Button";
import { clampCueEdge, cuesOf, formatTenths } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { Cue, Frames, Id, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { timeToX } from "./timelineMath";
import styles from "./Timeline.module.css";
import cc from "./CaptionLane.module.css";

/** The CC lane's height (18 desktop.md: 26 px, cue radius 6, selected outline 2). */
export const CC_LANE = 26;

type EdgeDrag = { id: Id; edge: "start" | "end"; x0: number; from: Frames; at: Frames };

/**
 * 18C/18E: the captions as a lane above the tracks. A click selects a cue and seeks to it; dragging an edge
 * moves that edge on whole frames, shows its time, and commits once on release. Neighbours and the sound stay put.
 */
export function CaptionLane({ seq, top, ppf, width, headerWidth }: { seq: Sequence; top: number; ppf: number; width: number; headerWidth: number }) {
  const api = useEditorApi();
  const selected = useEditor((s) => s.selectedCueId);
  const [drag, setDrag] = useState<EdgeDrag | null>(null);
  const track = seq.captions!;
  const cues = cuesOf(seq);
  const fps = seq.fps;

  useEffect(() => {
    if (!drag) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setDrag(null);
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [drag !== null]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggle = (key: "hidden" | "locked") => {
    const on = !track[key];
    const [label, undo] =
      key === "hidden" ? (on ? ["Hid captions", "Hide captions"] : ["Showed captions", "Show captions"]) : on ? ["Locked captions", "Lock captions"] : ["Unlocked captions", "Unlock captions"];
    void api.getState().edit({ type: "captionTrack", patch: { [key]: on } }, label, undo);
  };
  const select = (c: Cue) => {
    api.getState().selectCue(c.id);
    api.getState().seek(c.start);
  };
  const grab = (e: ReactPointerEvent, c: Cue, edge: "start" | "end") => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ id: c.id, edge, x0: e.clientX, from: c[edge], at: c[edge] });
  };
  const move = (e: ReactPointerEvent) => {
    if (!drag) return;
    setDrag({ ...drag, at: clampCueEdge(cues, drag.id, drag.edge, drag.from + (e.clientX - drag.x0) / ppf) });
  };
  const drop = () => {
    if (!drag) return;
    setDrag(null);
    if (drag.at === drag.from) return;
    void api.getState().edit({ type: "cueTime", cueId: drag.id, [drag.edge]: drag.at }, `Moved the caption ${drag.edge} to ${formatTenths(drag.at, fps)}`, "Move caption edge");
  };

  return (
    <div className={styles.row} style={{ top, height: CC_LANE }} data-captions="" data-locked={track.locked || undefined}>
      <div className={styles.header} style={{ height: CC_LANE, width: headerWidth }}>
        <span className={cc.icon} title="Captions" aria-hidden>
          <Captions size={16} />
        </span>
        <IconButton label={track.hidden ? "Show captions" : "Hide captions"} aria-pressed={!!track.hidden} muted className={styles.trackBtn} data-slot="state" onClick={() => toggle("hidden")}>
          {track.hidden ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
        <IconButton
          label={track.locked ? "Unlock captions" : "Lock captions"}
          title={track.locked ? "Unlock captions" : "Lock captions so edits skip them"}
          aria-pressed={!!track.locked}
          muted
          className={styles.trackBtn}
          data-slot="lock"
          onClick={() => toggle("locked")}
        >
          <Lock size={15} strokeWidth={track.locked ? 2.75 : 2} />
        </IconButton>
      </div>
      <div className={`${styles.lane} ${cc.lane}`} style={{ left: headerWidth, width }} role="group" aria-label="Captions lane" data-hidden={track.hidden || undefined}>
        {cues.map((c) => {
          const start = drag?.id === c.id && drag.edge === "start" ? drag.at : c.start;
          const end = drag?.id === c.id && drag.edge === "end" ? drag.at : c.end;
          return (
            <div key={c.id} className={cc.cue} style={{ left: timeToX(start, ppf), width: Math.max(4, timeToX(end - start, ppf) - 2) }} data-selected={selected === c.id || undefined}>
              <button type="button" className={cc.body} aria-label={`Caption ${formatCompact(c.start, fps)}, ${c.text}`} aria-pressed={selected === c.id} onClick={() => select(c)}>
                {c.text}
              </button>
              {!track.locked &&
                (["start", "end"] as const).map((edge) => (
                  <span
                    key={edge}
                    className={cc.edge}
                    data-edge={edge}
                    aria-hidden
                    onPointerDown={(e) => grab(e, c, edge)}
                    onPointerMove={move}
                    onPointerUp={drop}
                    onPointerCancel={() => setDrag(null)}
                  />
                ))}
            </div>
          );
        })}
        {drag && (
          <span className={cc.readout} style={{ left: timeToX(drag.at, ppf) }} role="status">
            {formatTenths(drag.at, fps)}
          </span>
        )}
      </div>
    </div>
  );
}
