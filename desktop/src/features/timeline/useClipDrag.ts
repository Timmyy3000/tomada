import type { PointerEvent as ReactPointerEvent, RefObject } from "react";
import type { StoreApi } from "zustand";
import { clipName } from "../../domain/clips";
import { clipEnd, withLinked } from "../../domain/edits";
import { formatCompact } from "../../domain/time";
import type { Clip, Frames, Id } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { moveDelta, moveLabel, planMove, rowKind, splitPlan, trimDelta, trimLabel, type DragContext, type MovePlan, type RowKind, type SnapTarget } from "./editMath";
import { closedPart } from "./partEdits";
import { track } from "./track";
import { namesOf, who } from "./names";

/** Where the pointer is, for the readout beside it (client px). */
export interface At {
  x: number;
  y: number;
}

export type Drag = At &
  (
    /** `plan` is where everything lands (rows to create included); nothing is committed until the drop. */
    | { kind: "move"; ids: Id[]; draggedId: Id; delta: Frames; snap: SnapTarget | null; plan: MovePlan | null }
    | { kind: "trim"; clipId: Id; partners: Id[]; edge: "start" | "end"; delta: Frames; snap: SnapTarget | null }
    | { kind: "range"; start: Frames; end: Frames }
    /** A part of the film: how far it goes from `start`, and what stops it there. */
    | { kind: "part"; path: string; start: Frames; by: Frames; stop: string | null; snap: SnapTarget | null }
    /** Names of a time on the ruler, `at` its new one. `let`: let go, and there until it is saved. */
    | { kind: "moments"; ids: Id[]; at: Frames; by: Frames; snap: SnapTarget | null; let?: true }
  );

/** Row under the pointer: a track id, "new" for a ghost row of `kind`, or undefined. */
function rowAtPoint(x: number, y: number, kind: RowKind): Id | "new" | undefined {
  const el = document.elementFromPoint?.(x, y)?.closest<HTMLElement>("[data-track-id]");
  if (!el) return undefined;
  if (el.dataset.ghost !== undefined) return el.dataset.kind === kind ? "new" : undefined;
  return el.dataset.trackId;
}

/** The pointer on a clip: select, move, trim, split with the razor, or pick it for the Agent. */
export function useClipDrag(
  api: StoreApi<EditorStore>,
  { ctx, frameAtClient, scaleRef, setDrag, onPart }: {
    ctx: () => DragContext;
    frameAtClient: (clientX: number) => Frames;
    scaleRef: RefObject<{ pxPerFrame: number }>;
    setDrag: (drag: Drag | null) => void;
    /** A press on what is in a closed part of the film: it is for all of it. */
    onPart: (e: ReactPointerEvent<HTMLElement>, path: string) => void;
  },
) {
  /** Picking a clip adds a reference; it never selects, moves or trims. Locked tracks can be picked. */
  const pickClip = (clip: Clip) => {
    const s = api.getState();
    const p = s.project!;
    const t = p.sequence.tracks.find((x) => x.id === clip.trackId);
    const name = clipName(p.media, clip);
    s.completePick({ kind: "clip", clipId: clip.id, label: name, trackRef: t?.ref ?? "", start: clip.start, end: clipEnd(clip) });
  };

  const onClipPointerDown = (e: ReactPointerEvent<HTMLElement>, clip: Clip) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const s = api.getState();
    if (s.picking) {
      e.preventDefault();
      pickClip(clip);
      return;
    }
    const p = s.project!;
    if (s.tool === "razor" && !e.altKey) {
      // The razor cuts the clip (and its linked partner) where it was clicked; the selection is left alone.
      e.preventDefault();
      const at = frameAtClient(e.clientX);
      const plan = splitPlan(p.sequence, [clip.id], at);
      if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split there.");
      void s.edit({ type: "split", clipIds: plan.ids, at }, `Split ${who(namesOf(p, plan.ids))} at ${formatCompact(at, p.sequence.fps)}`, `Split ${who(namesOf(p, plan.ids))}`);
      return;
    }
    // Alt reaches the one clip, as in a linked pair.
    const part = e.altKey ? null : closedPart(p.sequence, s.openedPart, clip.group);
    if (part !== null) return onPart(e, part);
    const additive = e.shiftKey || e.ctrlKey || e.metaKey;
    // Selecting a linked clip selects its partner; Alt picks the one clip.
    const group = e.altKey ? [clip.id] : withLinked(p.sequence, [clip.id]);
    if (additive) {
      if (s.selectedClipIds.includes(clip.id)) s.selectClips(s.selectedClipIds.filter((id) => !group.includes(id)));
      else s.selectClips(group, true);
      return;
    }
    if (!s.selectedClipIds.includes(clip.id)) s.selectClips(group);
    if (e.altKey) return; // Alt-drag is a reference drag (ClipView starts it).
    const trackOf = (id: Id) => p.sequence.tracks.find((t) => t.id === id);
    if (trackOf(clip.trackId)?.locked) return;
    const ids = api.getState().selectedClipIds.filter((id) => {
      const c = p.sequence.clips.find((x) => x.id === id);
      return c && !trackOf(c.trackId)?.locked;
    });
    const kind = rowKind(trackOf(clip.trackId)!);
    // Only one clip or a linked picture + sound follows the pointer to another row. A wider selection
    // keeps its rows, and planMove refuses it when a clip would land on one that is not moving.
    const linked = withLinked(p.sequence, [clip.id]);
    const canChangeTrack = ids.every((id) => linked.includes(id));
    const startX = e.clientX;
    const startY = e.clientY;
    let moved = false;
    let current: Extract<Drag, { kind: "move" }> = { kind: "move", ids, draggedId: clip.id, delta: 0, snap: null, plan: null, x: startX, y: startY };
    track(
      (ev) => {
        if (!moved && Math.abs(ev.clientX - startX) < 3 && Math.abs(ev.clientY - startY) < 3) return;
        moved = true;
        const raw = Math.round((ev.clientX - startX) / scaleRef.current.pxPerFrame);
        const { delta, snap } = moveDelta(ctx(), ids, raw);
        // Picture goes to the hovered video row, sound to the hovered audio row; the partner keeps sync.
        const target = canChangeTrack ? rowAtPoint(ev.clientX, ev.clientY, kind) : undefined;
        const plan = planMove(api.getState().project!.sequence, ids, delta, { clipId: clip.id, target }, p.media);
        current = { kind: "move", ids, draggedId: clip.id, delta, snap, plan, x: ev.clientX, y: ev.clientY };
        setDrag(current);
      },
      () => {
        setDrag(null);
        const plan = current.plan;
        if (!moved || !plan) return;
        if (!plan.ok) {
          api.getState().notify(plan.reason);
          return;
        }
        if (!plan.changed) return;
        const toId = plan.tracks[clip.id];
        const to = toId ? plan.placement.tracks.find((t) => t.id === toId) : undefined;
        void api.getState().edit(plan.op, moveLabel(namesOf(p, ids), plan.delta, p.sequence.fps, to), `Move ${who(namesOf(p, ids))}`);
      },
      () => setDrag(null),
    );
  };

  const onTrimPointerDown = (e: ReactPointerEvent<HTMLElement>, clip: Clip, edge: "start" | "end") => {
    if (e.button !== 0) return;
    // An additive press (Shift, Ctrl, Cmd) means the clip, not its edge: let it reach the clip.
    // Alt stays on the edge: it trims this clip without its linked partner. Alt reference drags start from the body.
    if (e.shiftKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    const p = api.getState().project!;
    // An edge press selects the clip as a body press would, then trims; a click without movement just selects.
    if (e.altKey) api.getState().selectClips([clip.id]);
    else if (!api.getState().selectedClipIds.includes(clip.id)) api.getState().selectClips(withLinked(p.sequence, [clip.id]));
    const asset = p.media.find((m) => m.id === clip.assetId);
    // A clip without a file (a title) has no source to run out of, as in applyEdit.
    const assetDur = asset?.duration ?? Number.MAX_SAFE_INTEGER;
    // Linked picture and sound trim together unless Alt is held.
    const partners = e.altKey ? [] : withLinked(p.sequence, [clip.id]).filter((id) => id !== clip.id);
    const startX = e.clientX;
    let current: Extract<Drag, { kind: "trim" }> = { kind: "trim", clipId: clip.id, partners, edge, delta: 0, snap: null, x: startX, y: e.clientY };
    setDrag(current);
    track(
      (ev) => {
        const raw = Math.round((ev.clientX - startX) / scaleRef.current.pxPerFrame);
        const { delta, snap } = trimDelta(ctx(), clip, edge, raw, assetDur);
        current = { ...current, delta, snap, x: ev.clientX, y: ev.clientY };
        setDrag(current);
      },
      () => {
        setDrag(null);
        if (current.delta === 0) return;
        const label = trimLabel(clipName(p.media, clip), edge, current.delta, p.sequence.fps);
        void (async () => {
          const s = api.getState();
          await s.edit(
            { type: "batch", ops: [clip.id, ...partners].map((id) => ({ type: "trim" as const, clipId: id, edge, delta: current.delta })) },
            label,
            `Trim ${clipName(p.media, clip)}`,
          );
        })();
      },
      () => setDrag(null),
    );
  };

  return { pickClip, onClipPointerDown, onTrimPointerDown };
}
