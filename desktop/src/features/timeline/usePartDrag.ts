import type { PointerEvent as ReactPointerEvent, RefObject } from "react";
import type { StoreApi } from "zustand";
import { partNamed, partShift } from "../../domain/parts";
import type { EditorStore } from "../../state/store";
import { nearestSnap, snapTargets, type DragContext } from "./editMath";
import { movePart, stopName } from "./partEdits";
import { track } from "./track";
import type { Drag } from "./useClipDrag";

/** The pointer on a part of the film, by its bar or by anything in it: all of it is selected, and moves as far as there is room. */
export function usePartDrag(api: StoreApi<EditorStore>, { ctx, scaleRef, setDrag }: { ctx: () => DragContext; scaleRef: RefObject<{ pxPerFrame: number }>; setDrag: (drag: Drag | null) => void }) {
  return (e: ReactPointerEvent<HTMLElement>, path: string) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const s = api.getState();
    if (s.picking) return;
    s.selectPart(path);
    const p = s.project!;
    const part = partNamed(p.sequence, path);
    if (!part || s.tool !== "select") return;
    const from = e.clientX;
    const no = s.unsupported("moveGroup") ?? (part.locked ? `“${path}” is locked. Unlock it to move it.` : null);
    let told = false;
    let now: Extract<Drag, { kind: "part" }> | null = null;
    track(
      (ev) => {
        if (!now && Math.abs(ev.clientX - from) < 3) return;
        if (no) {
          if (!told) api.getState().notify(no);
          told = true;
          return;
        }
        const raw = Math.round((ev.clientX - from) / scaleRef.current.pxPerFrame);
        const c = ctx();
        const snap = c.snapping ? nearestSnap([part.start + raw, part.end + raw], snapTargets(c.seq, c.media, part.clips.map((x) => x.id), c.playhead), c.threshold) : null;
        const wish = raw + (snap?.offset ?? 0);
        const { by, stop } = partShift(p.sequence, part, wish);
        now = { kind: "part", path, start: part.start, by, stop: stop ? stopName(p.media, stop) : null, snap: snap && by === wish ? snap.target : null, x: ev.clientX, y: ev.clientY };
        setDrag(now);
      },
      () => {
        setDrag(null);
        if (now?.by) void movePart(api, part, now.by);
        else if (now?.stop) api.getState().notify(`${now.stop} is in the way.`);
      },
      () => setDrag(null),
    );
  };
}
