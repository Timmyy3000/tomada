import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import type { StoreApi } from "zustand";
import type { Id, Track } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { track } from "./track";
import { isAudioTrack, ROLE_LABEL } from "./trackStyle";

/** Between two rows (px). */
export const ROW_GAP = 4;
export const trackName = (t: Track) => `${ROLE_LABEL[t.role]} track`;

export type TrackReorder = ReturnType<typeof useTrackReorder>;

/**
 * 22H track reorder: a track moves among the tracks of its own kind (pictures or sound), by dragging its icon up or down
 * or by Alt+Up/Down on it. One edit per drop or key press; Escape cancels a drag.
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
  /** A track being dragged: how far its row is from its place, and the gap among its kind where it would go. */
  const [held, setReorder] = useState<{ id: Id; by: number; gap: number | null; valid: boolean; x: number; y: number } | null>(null);
  // An agent or an undo can take the track away while it is in the hand: nothing is drawn or said of it from then on,
  // and the drag ends, as it does for any change of the tracks: its places were worked out for those before.
  const reorder = held && tracks.some((t) => t.id === held.id) ? held : null;
  const cancel = useRef(() => {});
  const list = tracks.map((t) => t.id).join();
  useEffect(() => () => cancel.current(), [list]);
  /** The last track move, said to screen readers. */
  const [moved, setMoved] = useState("");
  /** The click that ends a drag is not one on the icon. */
  const dragged = useRef(false);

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
  /** Where a drag at row y would land: the gap among its kind's rows, null for no change; invalid over the other kind. */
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
  /** What a drop here would do: what the track would be in front of, or above. */
  const says = !reorder ? null : (() => {
    const t = tracks.find((x) => x.id === reorder.id)!;
    const sound = isAudioTrack(t);
    if (!reorder.valid) return `Only among the ${sound ? "sound" : "video"} tracks`;
    if (reorder.gap === null) return `${t.ref} stays here`;
    const next = kindRows(t)[reorder.gap];
    return next ? `${sound ? "Above" : "In front of"} ${next.ref}` : `${sound ? "Below" : "Behind"} ${kindRows(t).at(-1)!.ref}`;
  })();
  const reorderTrack = reorder ? tracks.find((t) => t.id === reorder.id) : undefined;

  /** One place up (-1) or down (1), by key or menu; null where there is none. */
  const step = (t: Track, by: -1 | 1): (() => void) | null => {
    const rows = kindRows(t);
    const at = rows.findIndex((x) => x.id === t.id) + by;
    if (!rows[at]) return null;
    // Ids follow the place (V1, A2), so focus goes to the icon now at the new place.
    return () =>
      void moveTrackTo(t, at).then((ok) => ok && requestAnimationFrame(() => {
        const now = api.getState().project!.sequence.tracks.filter((x) => isAudioTrack(x) === isAudioTrack(t))[at];
        if (now) document.querySelector<HTMLElement>(`[data-track-id="${CSS.escape(now.id)}"] [data-grip]`)?.focus();
      }));
  };
  const onIconKeyDown = (t: Track) => (e: KeyboardEvent) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    e.stopPropagation();
    step(t, e.key === "ArrowUp" ? -1 : 1)?.();
  };
  /** A press on a track's icon. Up or down takes the track to another place; sideways it is `away`'s, to the Agent. */
  const onIconPointerDown = (t: Track, top: number, away: (e: ReactPointerEvent<HTMLElement>) => void) => (e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    const { clientX: x, clientY: y } = e;
    const origin = e.currentTarget.closest<HTMLElement>("[data-track-id]")!.getBoundingClientRect().top - top;
    let way: "none" | "place" | "away" = "none";
    let gap: number | null = null;
    // Where the pointer is, not where it last moved: never a stale gap.
    const at = (ev: PointerEvent) => {
      const to = reorderGap(t, ev.clientY - origin);
      gap = to.gap;
      setReorder({ id: t.id, by: ev.clientY - y, ...to, x: ev.clientX, y: ev.clientY });
    };
    const end = track(
      (ev) => {
        if (way === "none") {
          const [dx, dy] = [Math.abs(ev.clientX - x), Math.abs(ev.clientY - y)];
          if (Math.hypot(dx, dy) < 4) return;
          way = dy >= dx && kindRows(t).length > 1 ? "place" : "away";
          if (way === "away") away(e);
        }
        if (way === "place") at(ev);
      },
      (ev) => {
        cancel.current = () => {};
        if (way !== "place") return;
        at(ev);
        setReorder(null);
        dragged.current = true;
        setTimeout(() => (dragged.current = false), 0);
        if (gap === null) return;
        const from = kindRows(t).findIndex((x) => x.id === t.id);
        void moveTrackTo(t, gap > from ? gap - 1 : gap);
      },
      () => {
        cancel.current = () => {};
        setReorder(null);
      },
    );
    cancel.current = end;
  };

  return { reorder, says, moved, dragged, kindRows, reorderRuleY, reorderTrack, step, onIconKeyDown, onIconPointerDown };
}
