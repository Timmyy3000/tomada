import { clipEnd } from "../../domain/edits";
import type { Clip, Frames, Id, MediaAsset, Project, Track } from "../../domain/types";
import { clampTrim, landingText, placementConsequence, rowKind, trimReadout, type MovePlan } from "./editMath";
import { RULER_HEIGHT, timeToX, TRACK_AREA_LEFT } from "./timelineMath";
import { rangeReadout } from "./trackStyle";
import styles from "./Timeline.module.css";
import type { Drag } from "./useClipDrag";
import type { Span } from "./useRulerDrag";
import type { Slot, FileSlot, PendingDrop } from "./useTimelineDrop";

/** Landing and "Shows over …" for a planned move, read from the would-be sequence. */
function moveReadout(project: Project, plan: MovePlan, draggedId: Id): string {
  if (!plan.ok) return plan.reason;
  const seq = project.sequence;
  const dragged = seq.clips.find((c) => c.id === draggedId);
  if (!dragged) return "";
  const kindOf = (c: Clip) => rowKind(seq.tracks.find((t) => t.id === c.trackId)!);
  const moving = Object.keys(plan.placement.rows);
  const partner = seq.clips.find((c) => c.id !== dragged.id && moving.includes(c.id) && c.linkId && c.linkId === dragged.linkId && kindOf(c) !== kindOf(dragged));
  const picture = kindOf(dragged) === "picture" ? dragged : partner;
  const sound = kindOf(dragged) === "sound" ? dragged : partner;
  const rowsChanged = Object.keys(plan.tracks).length > 0;
  const landing = rowsChanged ? landingText(plan.placement, { picture: picture && plan.placement.rows[picture.id], sound: sound && plan.placement.rows[sound.id] }) : "";
  const consequence = picture
    ? placementConsequence({ ...seq, tracks: plan.placement.tracks }, project.media, plan.placement.rows[picture.id]!, picture.start + plan.delta, clipEnd(picture) + plan.delta, moving)
    : null;
  return [landing, consequence].filter(Boolean).join(" · ");
}

/** What a drag says, in the ruler band: the picked range, the trim, a refused move, files being imported; the rest to screen readers. */
export function DragReadouts({
  project,
  fps,
  ppf,
  drag,
  pickDrag,
  trimClip,
  trimAsset,
  slot,
  fileSlot,
  pending,
}: {
  project: Project;
  fps: number;
  ppf: number;
  drag: Drag | null;
  pickDrag: Span | null;
  /** The clip being trimmed, and its file. */
  trimClip: Clip | undefined;
  trimAsset: MediaAsset | undefined;
  slot: Slot | null;
  fileSlot: FileSlot | null;
  pending: PendingDrop[];
}) {
  const X = (f: Frames) => TRACK_AREA_LEFT + timeToX(f, ppf);
  const dragged = drag?.kind === "move" ? project.sequence.clips.find((c) => c.id === drag.draggedId) : undefined;
  const moveText = drag?.kind === "move" && drag.plan && dragged ? moveReadout(project, drag.plan, drag.draggedId) : "";
  return (
    <>
      {pickDrag && (
        <span className={styles.pickReadout} style={{ left: X(Math.min(pickDrag.start, pickDrag.end)) }} role="status">
          {rangeReadout(pickDrag.start, pickDrag.end, fps)}
        </span>
      )}
      {trimClip && trimAsset && drag?.kind === "trim" && (
        <span className={styles.readout} style={{ left: X(drag.edge === "start" ? trimClip.start + drag.delta : clipEnd(trimClip) + drag.delta) }} role="status">
          {trimReadout(trimClip, drag.edge, drag.delta, trimAsset.duration, fps)}
        </span>
      )}
      {/* Drags show no hint bubbles: the ghost, the drop slot and the new-row placeholder say where a clip
          lands. Only a refused move gets a visible reason; landings are announced to screen readers. */}
      {moveText && dragged && drag?.kind === "move" && drag.plan && !drag.plan.ok && (
        <span className={styles.dropReadout} style={{ left: X(dragged.start) }} data-blocked="" role="status">
          {moveText}
        </span>
      )}
      {moveText && drag?.kind === "move" && drag.plan?.ok && (
        <span className="visually-hidden" role="status" data-landing>
          {moveText}
        </span>
      )}
      {slot && (
        <span className="visually-hidden" role="status" data-landing>
          {slot.label}
          {slot.consequence && ` ${slot.consequence}`}
        </span>
      )}
      {fileSlot && (
        <span className="visually-hidden" role="status" data-landing>
          {fileSlot.label}
        </span>
      )}
      {/* Dropped files importing: a visible status where they will land, until they're placed. */}
      {pending.map((m) => (
        <span key={m.key} className={styles.dropReadout} style={{ left: X(m.start) }} role="status" data-testid="pending-drop">
          {m.label}
        </span>
      ))}
    </>
  );
}

/** What a drag draws over the tracks: the picked range, the snap line, the trimmed edge, and where files will land. */
export function DragMarks({
  ppf,
  drag,
  pickDrag,
  trimClip,
  trimAsset,
  fileSlot,
  pending,
  tracks,
  rowTop,
  rowHeight,
  lastRowBottom,
}: {
  ppf: number;
  drag: Drag | null;
  pickDrag: Span | null;
  trimClip: Clip | undefined;
  trimAsset: MediaAsset | undefined;
  fileSlot: FileSlot | null;
  pending: PendingDrop[];
  tracks: Track[];
  rowTop: Map<Id, number>;
  rowHeight: (t: Track) => number;
  lastRowBottom: number;
}) {
  const X = (f: Frames) => TRACK_AREA_LEFT + timeToX(f, ppf);
  const snapLine = drag && drag.kind !== "range" ? drag.snap?.frame : undefined;
  return (
    <>
      {/* Pick range: accent fill, edge lines across the tracks and a readout. */}
      {pickDrag && (
        <>
          <span
            className={styles.pickFill}
            style={{ left: X(Math.min(pickDrag.start, pickDrag.end)), width: timeToX(Math.abs(pickDrag.end - pickDrag.start), ppf), bottom: 0 }}
            aria-hidden
          />
          <span className={styles.pickEdge} style={{ left: X(Math.min(pickDrag.start, pickDrag.end)) - 1, bottom: 0 }} aria-hidden />
          <span className={styles.pickEdge} style={{ left: X(Math.max(pickDrag.start, pickDrag.end)) - 1, bottom: 0 }} aria-hidden />
        </>
      )}

      {/* Snap guide, playhead and readouts */}
      {snapLine !== undefined && <span className={styles.snapLine} style={{ left: X(snapLine) - 1, top: RULER_HEIGHT - 4, bottom: 0 }} aria-hidden />}
      {trimClip && drag?.kind === "trim" && (
        <span
          className={styles.guide}
          style={{
            left: X(drag.edge === "start" ? trimClip.start + clampTrim(trimClip, "start", drag.delta, trimAsset?.duration ?? Infinity) : clipEnd(trimClip) + clampTrim(trimClip, "end", drag.delta, trimAsset?.duration ?? Infinity)) - 1,
            top: rowTop.get(trimClip.trackId) ?? 0,
            height: rowHeight(tracks.find((x) => x.id === trimClip.trackId) ?? tracks[0]!),
          }}
          aria-hidden
        />
      )}
      {/* Where OS files would land (hover) and where dropped files are importing. */}
      {fileSlot && (
        <span className={styles.dropMarker} style={{ left: X(fileSlot.start) - 1, top: fileSlot.rowId && rowTop.has(fileSlot.rowId) ? rowTop.get(fileSlot.rowId) : RULER_HEIGHT, height: fileSlot.rowId && rowTop.has(fileSlot.rowId) ? rowHeight(tracks.find((x) => x.id === fileSlot.rowId)!) : lastRowBottom - RULER_HEIGHT }} aria-hidden />
      )}
      {pending.map((m) => (
        <span key={m.key} className={styles.dropMarker} data-pending="" style={{ left: X(m.start) - 1, top: m.rowId && rowTop.has(m.rowId) ? rowTop.get(m.rowId) : RULER_HEIGHT, height: m.rowId && rowTop.has(m.rowId) ? rowHeight(tracks.find((x) => x.id === m.rowId)!) : lastRowBottom - RULER_HEIGHT }} aria-hidden />
      ))}
    </>
  );
}
