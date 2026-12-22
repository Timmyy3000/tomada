import { useEffect, useState, type HTMLAttributes } from "react";
import type { StoreApi } from "zustand";
import type { Id, Track } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { isAudioTrack, ROLE_LABEL } from "./trackStyle";

/** Between two rows (px). */
export const ROW_GAP = 4;
export const trackName = (t: Track) => `${ROLE_LABEL[t.role]} track`;

export type TrackReorder = ReturnType<typeof useTrackReorder>;

/**
 * 22H track reorder: a track moves among the tracks of its own kind (pictures or sound), by its grip or by
 * Alt+Up/Down on the focused grip. One edit per drop or key press; Escape cancels a drag.
 */
export function useTrackReorder(
  api: StoreApi<EditorStore>,
  { tracks, isGhost, rowTop, rowHeight, extent }: {
    tracks: Track[];
    isGhost: (t: Track) => boolean;
    rowTop: Map<Id, number>;
    rowHeight: (t: Track) => number;
    /** A row and its open keyframe lanes. */
    extent: (t: Track) => number;
  },
) {
  /** 22H: a track being dragged by its grip. `y` is the pointer in row coordinates; `gap` the insertion gap among its kind. */
  const [reorder, setReorder] = useState<{ id: Id; y: number; gap: number | null; valid: boolean; origin: number } | null>(null);
  /** The last track move, said to screen readers. */
  const [moved, setMoved] = useState("");
  const reordering = reorder !== null;
  useEffect(() => {
    if (!reordering) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setReorder(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [reordering]);

  const kindRows = (t: Track) => tracks.filter((x) => !isGhost(x) && isAudioTrack(x) === isAudioTrack(t));
  const moveTrackTo = async (t: Track, position: number) => {
    const rows = kindRows(t);
    const from = rows.findIndex((x) => x.id === t.id);
    const target = rows[position];
    if (from < 0 || !target || position === from) return false;
    const where = `position ${position + 1} of ${rows.length}`;
    const ok = await api.getState().edit({ type: "moveTrack", trackId: t.id, to: target.id }, `Moved ${trackName(t)} to ${where}`, `Move ${trackName(t)}`);
    if (ok) setMoved(`${trackName(t)} moved to ${where}`);
    return ok;
  };
  /** Where a grip drag at row y would land: the gap among its kind's rows, null for no change; invalid over the other kind. */
  const reorderGap = (t: Track, at: number): { gap: number | null; valid: boolean } => {
    const rows = kindRows(t);
    const first = rows[0]!;
    const last = rows[rows.length - 1]!;
    const valid = isAudioTrack(t) ? at >= rowTop.get(first.id)! - ROW_GAP : at <= rowTop.get(last.id)! + extent(last) + ROW_GAP;
    if (!valid) return { gap: null, valid };
    const gap = rows.filter((x) => rowTop.get(x.id)! + rowHeight(x) / 2 < at).length;
    const from = rows.findIndex((x) => x.id === t.id);
    return { gap: gap === from || gap === from + 1 ? null : gap, valid };
  };
  const reorderRuleY = (t: Track, gap: number) => {
    const rows = kindRows(t);
    const above = rows[gap - 1];
    return above ? rowTop.get(above.id)! + extent(above) + ROW_GAP / 2 : rowTop.get(rows[0]!.id)! - ROW_GAP / 2;
  };
  const reorderTrack = reorder ? tracks.find((t) => t.id === reorder.id) : undefined;

  /** The pointer and the keys on a track's grip. `top` is its row's place. */
  const gripProps = (t: Track, top: number): HTMLAttributes<HTMLButtonElement> => ({
    onKeyDown: (e) => {
      if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
      e.preventDefault();
      e.stopPropagation();
      const rows = kindRows(t);
      const at = rows.findIndex((x) => x.id === t.id) + (e.key === "ArrowUp" ? -1 : 1);
      // Ids follow the place (V1, A2), so focus goes to the grip now at the new place.
      void moveTrackTo(t, at).then((ok) => ok && requestAnimationFrame(() => {
        const now = api.getState().project!.sequence.tracks.filter((x) => isAudioTrack(x) === isAudioTrack(t))[at];
        if (now) document.querySelector<HTMLElement>(`[data-track-id="${CSS.escape(now.id)}"] [data-grip]`)?.focus();
      }));
    },
    onPointerDown: (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      e.currentTarget.setPointerCapture?.(e.pointerId);
      const origin = e.currentTarget.closest<HTMLElement>("[data-track-id]")!.getBoundingClientRect().top - top;
      setReorder({ id: t.id, y: e.clientY - origin, gap: null, valid: true, origin });
    },
    onPointerMove: (e) => {
      if (reorder?.id !== t.id) return;
      const at = e.clientY - reorder.origin;
      setReorder({ ...reorder, y: at, ...reorderGap(t, at) });
    },
    onPointerUp: (e) => {
      if (reorder?.id !== t.id) return;
      setReorder(null);
      // Where the pointer is let go, not where it last moved: never a stale gap.
      const { gap } = reorderGap(t, e.clientY - reorder.origin);
      if (gap === null) return;
      const from = kindRows(t).findIndex((x) => x.id === t.id);
      void moveTrackTo(t, gap > from ? gap - 1 : gap);
    },
    onPointerCancel: () => setReorder(null),
    onLostPointerCapture: () => setReorder((r) => (r?.id === t.id ? null : r)),
  });

  return { reorder, moved, kindRows, reorderRuleY, reorderTrack, gripProps };
}
