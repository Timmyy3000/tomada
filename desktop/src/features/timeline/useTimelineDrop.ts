import { useRef, useState, type RefObject } from "react";
import type { StoreApi } from "zustand";
import { useDropZone, type DragItem, type Verdict } from "../../app/dnd/itemDrag";
import type { Frames, Id, MediaAsset, Track } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { landingText, nearestSnap, placementConsequence, planInsert, snapTargets, type Placement, type RowKind, type SnapTarget } from "./editMath";
import { snapThresholdFrames } from "./timelineMath";

/** "0:12:00" — minutes, seconds, frames. */
const formatShort = (f: Frames, fps: number) => {
  const r = Math.round(fps);
  const total = Math.floor(Math.max(0, f) / r);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}:${String(Math.max(0, f) % r).padStart(2, "0")}`;
};

export interface Slot {
  /** The hovered row ("new" for a ghost row, undefined for the default row); the drop re-plans from it. */
  target: Id | "new" | undefined;
  start: Frames;
  duration: Frames;
  name: string;
  label: string;
  consequence: string | null;
  /** What it has snapped to. */
  snap: string | null;
  placement: Extract<Placement, { ok: true }>;
}

/** Files from the OS hovering: where they would go once imported. */
export interface FileSlot {
  start: Frames;
  rowId: Id | null;
  label: string;
  /** The row's track, by its name. */
  on?: string | undefined;
}

/** Dropped files being imported, shown where they will land. */
export interface PendingDrop extends FileSlot {
  key: number;
}

/** Drops: Media items and files from the OS, as pointer drags (see app/dnd/itemDrag.ts) */
export function useTimelineDrop(
  api: StoreApi<EditorStore>,
  { fps, frameAtClient, scaleRef, isGhost }: {
    fps: number;
    frameAtClient: (clientX: number) => Frames;
    scaleRef: RefObject<{ pxPerFrame: number }>;
    isGhost: (t: Track) => boolean;
  },
) {
  const [slot, setSlot] = useState<Slot | null>(null);
  const [rejectTrack, setRejectTrack] = useState<Id | null>(null);
  const [fileSlot, setFileSlot] = useState<FileSlot | null>(null);
  const [pending, setPending] = useState<PendingDrop[]>([]);
  const pendingKey = useRef(0);

  /** Time and row under a viewport point. Over the ruler or below the rows the row is left to the placement rules. */
  const dropPoint = (x: number, y: number, kind: RowKind | null) => {
    const el = document.elementFromPoint?.(x, y)?.closest<HTMLElement>("[data-track-id]") ?? null;
    const rowId = el?.dataset.trackId ?? null;
    let target: Id | "new" | undefined;
    let wrongGhost: RowKind | null = null;
    if (el?.dataset.ghost !== undefined) {
      if (kind && el?.dataset.kind === kind) target = "new";
      else if (kind) wrongGhost = el!.dataset.kind as RowKind;
    } else if (rowId) target = rowId;
    // On the empty timeline (one bed, no rows) everything lands at the start.
    const start = api.getState().project!.sequence.clips.length === 0 ? 0 : frameAtClient(x);
    return { start, rowId, target, wrongGhost };
  };

  /** Where a Media item would land at a point: the same rules the drop commits with. Pure: no state is set. */
  const planAssetAt = (asset: MediaAsset, x: number, y: number) => {
    const s = api.getState();
    const p = s.project!;
    const dur = Math.max(1, asset.duration);
    const kind: RowKind = asset.kind === "audio" ? "sound" : "picture";
    const pt = dropPoint(x, y, kind);
    let start = pt.start;
    let snap: SnapTarget | null = null;
    if (s.snapping) {
      const hit = nearestSnap([start, start + dur], snapTargets(p.sequence, p.media, [], s.frame), snapThresholdFrames(scaleRef.current.pxPerFrame));
      if (hit && start + hit.offset >= 0) {
        start += hit.offset;
        snap = hit.target;
      }
    }
    const placement: Placement = pt.wrongGhost
      ? { ok: false, reason: `That new track is for ${pt.wrongGhost === "picture" ? "video" : "audio"}. Drop ${asset.name} on ${kind === "picture" ? "a video" : "an audio"} track.` }
      : planInsert(p.sequence, asset, start, dur, pt.target);
    return { asset, dur, start, snap, target: pt.target, rowId: pt.rowId, placement };
  };

  const hoverAsset = (asset: MediaAsset, x: number, y: number): Verdict => {
    const plan = planAssetAt(asset, x, y);
    const { placement, start, dur, snap, target } = plan;
    if (!placement.ok) {
      setSlot(null);
      setRejectTrack(plan.rowId);
      return { ok: false, reason: placement.reason };
    }
    setRejectTrack(null);
    const p = api.getState().project!;
    const where = landingText(placement, { picture: placement.rows.picture, sound: placement.rows.sound });
    const label = `${snap ? snap.label : "Places"} · ${formatShort(start, fps)} – ${formatShort(start + dur, fps)} · ${where.replace(/^Lands on /, "")}`;
    const pictureRow = placement.rows.picture;
    const consequence = pictureRow ? placementConsequence({ ...p.sequence, tracks: placement.tracks }, p.media, pictureRow, start, start + dur) : null;
    const key = (x: Slot | null) => (x ? `${x.target}|${x.start}|${x.label}|${x.placement.tracks.length}` : "");
    const next: Slot = { target, start, duration: dur, name: asset.name, label, consequence, snap: snap?.label ?? null, placement };
    setSlot((cur) => (key(cur) === key(next) ? cur : next));
    return { ok: true };
  };

  const hoverFiles = (paths: string[], x: number, y: number): Verdict => {
    const p = api.getState().project!;
    const pt = dropPoint(x, y, null);
    const row = pt.rowId ? p.sequence.tracks.find((t) => t.id === pt.rowId) : undefined;
    if (row?.locked) {
      setFileSlot(null);
      setRejectTrack(row.id);
      return { ok: false, reason: `${row.ref} is locked.` };
    }
    setRejectTrack(null);
    const what = paths.length === 1 ? (paths[0]!.split(/[\\/]/).pop() ?? "1 file") : paths.length ? `${paths.length} files` : "the files";
    const label = `Imports ${what} and places ${paths.length > 1 ? "them" : "it"} at ${formatShort(pt.start, fps)}${row ? ` on ${row.ref}` : ""}`;
    setFileSlot((cur) => (cur && cur.start === pt.start && cur.rowId === (row?.id ?? null) && cur.label === label ? cur : { start: pt.start, rowId: row?.id ?? null, label, on: row?.ref }));
    return { ok: true };
  };

  const clearDropPreview = () => {
    setSlot(null);
    setFileSlot(null);
    setRejectTrack(null);
  };

  const dropFiles = async (paths: string[], x: number, y: number) => {
    const pt = dropPoint(x, y, null);
    const s = api.getState();
    const row = pt.rowId ? s.project!.sequence.tracks.find((t) => t.id === pt.rowId) : undefined;
    if (row?.locked) return s.notify(`Nothing placed: ${row.ref} is locked.`);
    // Shown at once where the files will land, while they import.
    const key = ++pendingKey.current;
    const label = `Importing ${paths.length === 1 ? "1 file" : `${paths.length} files`}…`;
    setPending((cur) => [...cur, { key, start: pt.start, rowId: row?.id ?? null, label }]);
    try {
      await s.dropFilesOnTimeline(paths, pt.start, row && !isGhost(row) ? row.id : undefined);
    } finally {
      setPending((cur) => cur.filter((x) => x.key !== key));
    }
  };

  useDropZone("timeline", {
    over: (item: DragItem, x, y) => {
      if (api.getState().picking) return null;
      if (item.kind === "files") return hoverFiles(item.paths, x, y);
      if (item.kind !== "asset") return null;
      const asset = api.getState().project?.media.find((m) => m.id === item.assetId);
      if (!asset) return { ok: false, reason: "That media item is no longer in this project." };
      return hoverAsset(asset, x, y);
    },
    leave: clearDropPreview,
    drop: (item: DragItem, x, y) => {
      clearDropPreview();
      const s = api.getState();
      if (s.picking) return;
      if (item.kind === "files") return void dropFiles(item.paths, x, y);
      if (item.kind !== "asset") return;
      const asset = s.project?.media.find((m) => m.id === item.assetId);
      if (!asset) return s.notify("That media item is no longer in this project.");
      // Planned again from the release point, never from hover state a render may not have caught up with.
      const plan = planAssetAt(asset, x, y);
      if (!plan.placement.ok) return s.notify(plan.placement.reason);
      // The one insert path (store.insertMedia): re-planned against the sequence when its turn comes.
      void s.insertMedia(asset.id, { start: plan.start, duration: plan.dur, ...(plan.target !== undefined ? { target: plan.target } : {}) });
    },
  });

  return { slot, rejectTrack, fileSlot, pending };
}
