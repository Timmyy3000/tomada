import { backwards, room } from "../../domain/speed";
import { useItemDrag } from "../../app/dnd/itemDrag";
import { PointerReadout } from "../../components/PointerReadout";
import { clipEnd } from "../../domain/edits";
import type { Clip, Frames, Id, MediaAsset, Project, Track } from "../../domain/types";
import { clampTrim, formatSeconds, landingText, placementConsequence, rowKind, type MovePlan } from "./editMath";
import { byHow, clock, movedBy, spanOf, trimmedTo } from "./names";
import { RULER_HEIGHT, timeToX } from "./timelineMath";
import styles from "./Timeline.module.css";
import type { At, Drag } from "./useClipDrag";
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

/** Said beside the pointer while a Media item is over the timeline: right of the item's own picture. */
function AtItem({ says, detail, sr }: { says: string; detail: string | null; sr: string }) {
  const { x, y, source } = useItemDrag();
  return (
    <PointerReadout x={source === "pointer" ? x + 38 : x} y={source === "pointer" ? y - 28 : y} detail={detail}>
      {says}
      <span className="visually-hidden"> {sr}</span>
    </PointerReadout>
  );
}

/** "Snaps to start of beach.mov" → "at the start of beach.mov". */
const snappedAt = (label: string) => label.replace(/^Snaps to /, "at the ");

/** What a drag says, by the pointer: one readout for every kind. Where a clip lands is also said to screen readers. */
export function DragReadouts({
  heads,
  project,
  fps,
  ppf,
  drag,
  pickDrag,
  trimClip,
  trimAsset,
  reorder,
  slot,
  fileSlot,
  pending,
}: {
  heads: number;
  project: Project;
  fps: number;
  ppf: number;
  drag: Drag | null;
  pickDrag: (Span & At) | null;
  /** The clip being trimmed, and its file. */
  trimClip: Clip | undefined;
  trimAsset: MediaAsset | undefined;
  /** A track on its way to another place. */
  reorder: (At & { says: string | null; valid: boolean }) | null;
  slot: Slot | null;
  fileSlot: FileSlot | null;
  pending: PendingDrop[];
}) {
  return (
    <>
      <Readout {...{ project, fps, drag, pickDrag, trimClip, trimAsset, reorder, slot, fileSlot }} />
      {/* Dropped files importing: a visible status where they will land, until they're placed. */}
      {pending.map((m) => (
        <span key={m.key} className={styles.pending} style={{ left: heads + timeToX(m.start, ppf) }} role="status" data-testid="pending-drop">
          {m.label}
        </span>
      ))}
    </>
  );
}

function Readout({ project, fps, drag, pickDrag, trimClip, trimAsset, reorder, slot, fileSlot }: Omit<Parameters<typeof DragReadouts>[0], "heads" | "ppf" | "pending">) {
  if (reorder?.says) {
    return (
      <PointerReadout x={reorder.x} y={reorder.y} warn={!reorder.valid}>
        {reorder.says}
      </PointerReadout>
    );
  }
  const span = pickDrag ?? (drag?.kind === "range" ? drag : null);
  if (span) {
    const { says, detail } = spanOf(span.start, span.end, fps);
    return (
      <PointerReadout x={span.x} y={span.y} detail={detail}>
        {says}
      </PointerReadout>
    );
  }
  if (drag?.kind === "trim" && trimClip) {
    const { edge } = drag;
    const source = trimAsset?.duration ?? Infinity;
    const d = clampTrim(trimClip, edge, drag.delta, source);
    const start = trimClip.start + (edge === "start" ? d : 0);
    const end = clipEnd(trimClip) + (edge === "end" ? d : 0);
    // Nothing left of the file on that side.
    const free = room(trimClip, source);
    const spent = trimAsset && (edge === "start" ? d <= 0 && -d >= free.start : d >= 0 && d >= free.end);
    // Backwards, its end is where the file starts.
    const first = (edge === "start") !== backwards(trimClip);
    const { says, detail } = trimmedTo(edge, start, end, d, fps);
    return (
      <PointerReadout x={drag.x} y={drag.y} detail={spent ? clock(first ? 0 : source, fps) : detail}>
        {spent ? `${trimAsset.name} ${first ? "starts" : "ends"} here` : says}
      </PointerReadout>
    );
  }
  if (drag?.kind === "part") {
    const { says, detail } = movedBy(drag.start + drag.by, drag.by, fps);
    return (
      <PointerReadout x={drag.x} y={drag.y} detail={drag.stop ? `${drag.stop} is in the way` : detail} warn={!!drag.stop}>
        {says}
      </PointerReadout>
    );
  }
  if (drag?.kind === "moments" && !drag.let) {
    return (
      <PointerReadout x={drag.x} y={drag.y} detail={`${drag.ids.join(", ")} at ${clock(drag.at, fps)}`}>
        {byHow(drag.by, fps)}
      </PointerReadout>
    );
  }
  if (drag?.kind === "move" && drag.plan) {
    const { plan } = drag;
    const dragged = project.sequence.clips.find((c) => c.id === drag.draggedId);
    if (!dragged) return null;
    const about = moveReadout(project, plan, drag.draggedId);
    if (!plan.ok) {
      return (
        <PointerReadout x={drag.x} y={drag.y} warn>
          {about}
        </PointerReadout>
      );
    }
    const start = dragged.start + plan.delta;
    const row = plan.tracks[dragged.id];
    const to = row && row !== dragged.trackId ? landsOn(plan.placement, row) : null;
    // Its linked sound may land elsewhere, where it has another level: said, not only heard.
    const partner = project.sequence.clips.find((c) => c.id !== dragged.id && !!c.linkId && c.linkId === dragged.linkId && !!plan.tracks[c.id]);
    const partnerTo = partner && plan.placement.tracks.find((t) => t.id === plan.tracks[partner.id]);
    const { says, detail: by } = to ? { says: `${to}, ${clock(start, fps)}`, detail: plan.delta ? byHow(plan.delta, fps) : undefined } : movedBy(start, plan.delta, fps);
    const besides = partnerTo && `${rowKind(partnerTo)} to ${partnerTo.ref}${plan.placement.created.some((r) => r.track.id === partnerTo.id) ? ", a new track" : ""}${partnerTo.muted ? ", muted" : ""}`;
    const detail = [by, besides].filter(Boolean).join(" · ") || undefined;
    return (
      <PointerReadout x={drag.x} y={drag.y} detail={detail}>
        {says}
        {about && <span className="visually-hidden"> {about}</span>}
      </PointerReadout>
    );
  }
  if (slot) {
    const row = slot.placement.rows.picture ?? slot.placement.rows.sound;
    const made = row && slot.placement.created.some((r) => r.track.id === row);
    return (
      <AtItem
        says={made ? `New track, ${clock(slot.start, fps)}` : `${clock(slot.start, fps)} to ${clock(slot.start + slot.duration, fps)}`}
        detail={slot.snap ? snappedAt(slot.snap) : made ? formatSeconds(slot.duration, fps) : null}
        sr={[slot.label, slot.consequence].filter(Boolean).join(" ")}
      />
    );
  }
  if (fileSlot) return <AtItem says={fileSlot.on ? `${fileSlot.on}, ${clock(fileSlot.start, fps)}` : clock(fileSlot.start, fps)} detail={null} sr={fileSlot.label} />;
  return null;
}

/** The row something lands on: its name, or that it is new. */
const landsOn = (p: Extract<MovePlan, { ok: true }>["placement"], row: Id) => (p.created.some((r) => r.track.id === row) ? "New track" : (p.tracks.find((t) => t.id === row)?.ref ?? ""));

/** What a drag draws over the tracks: where clips were, what a trim takes away, the picked range, the snap line, and where files will land. */
export function DragMarks({
  heads,
  clips,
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
  heads: number;
  clips: readonly Clip[];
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
  const X = (f: Frames) => heads + timeToX(f, ppf);
  const snapLine = drag && drag.kind !== "range" ? drag.snap?.frame : undefined;
  const rowOf = (id: Id) => {
    const t = tracks.find((x) => x.id === id);
    return t && rowTop.has(id) ? { top: rowTop.get(id)!, height: rowHeight(t) } : undefined;
  };
  // Only what is moved or trimmed: a move of a whole film would be one box for every clip of it, so past a few there are none.
  const moved = drag?.kind === "move" && drag.ids.length <= 12 && drag.plan?.ok && drag.plan.changed ? clips.filter((c) => drag.ids.includes(c.id) && rowTop.has(c.trackId)) : [];
  const d = trimClip && drag?.kind === "trim" ? clampTrim(trimClip, drag.edge, drag.delta, trimAsset?.duration ?? Infinity) : 0;
  const shorter = drag?.kind === "trim" && (drag.edge === "start" ? d > 0 : d < 0);
  const cut = shorter && trimClip ? clips.filter((c) => (c === trimClip || drag.partners.includes(c.id)) && rowTop.has(c.trackId)) : [];
  const [a, b] = pickDrag ? [Math.min(pickDrag.start, pickDrag.end), Math.max(pickDrag.start, pickDrag.end)] : [0, 0];
  const files = (m: FileSlot) => rowOf(m.rowId ?? "") ?? { top: RULER_HEIGHT, height: lastRowBottom - RULER_HEIGHT };
  return (
    <>
      {pickDrag && (
        <>
          <span className={styles.pickFill} style={{ left: X(a), width: timeToX(b - a, ppf) }} aria-hidden />
          <span className={styles.pickEdge} style={{ left: X(a) }} aria-hidden />
          <span className={styles.pickEdge} style={{ left: X(b) }} aria-hidden />
        </>
      )}
      {moved.map((c) => (
        <span key={c.id} className={styles.was} style={{ left: X(c.start), width: timeToX(c.duration, ppf) - 2, ...rowOf(c.trackId) }} data-was={c.id} aria-hidden />
      ))}
      {cut.map((c) => (
        <span key={c.id} className={styles.gone} style={{ left: X(shorter && drag.edge === "start" ? c.start : clipEnd(c) + d), width: Math.max(0, timeToX(Math.abs(d), ppf) - 2), ...rowOf(c.trackId) }} data-gone={c.id} aria-hidden />
      ))}
      {snapLine !== undefined && <span className={styles.snapLine} style={{ left: X(snapLine), top: 4, bottom: 8 }} aria-hidden />}
      {/* Where OS files would land (hover) and where dropped files are importing. */}
      {fileSlot && <span className={styles.dropMarker} style={{ left: X(fileSlot.start) - 1, ...files(fileSlot) }} aria-hidden />}
      {pending.map((m) => (
        <span key={m.key} className={styles.dropMarker} data-pending="" style={{ left: X(m.start) - 1, ...files(m) }} aria-hidden />
      ))}
    </>
  );
}
