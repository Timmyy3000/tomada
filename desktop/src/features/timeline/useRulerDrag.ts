import { useRef, useState, type Dispatch, type PointerEvent as ReactPointerEvent, type SetStateAction } from "react";
import type { StoreApi } from "zustand";
import { carried, freeAt } from "../../domain/moments";
import type { Frames } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { moveLabel, nearestSnap, snapTargets, type DragContext } from "./editMath";
import { rulerPickRange } from "./trackStyle";
import { track } from "./track";
import type { At, Drag } from "./useClipDrag";

export interface Span {
  start: Frames;
  end: Frames;
}

/** The pointer on the ruler and the playhead: seek, mark a range (Shift), pick one for the Agent, or move the name of a time. */
export function useRulerDrag(api: StoreApi<EditorStore>, fps: number, frameAtClient: (clientX: number) => Frames, setDrag: Dispatch<SetStateAction<Drag | null>>, ctx: () => DragContext) {
  const [range, setRange] = useState<Span | null>(null);
  const [pickDrag, setPickDrag] = useState<(Span & At) | null>(null);

  const seekTimeline = (f: Frames) => {
    const s = api.getState();
    if (s.playTarget === "source") s.backToTimeline();
    api.getState().seek(f);
  };

  /** A name was let go and isn’t saved yet: the ruler shows it where the project doesn’t have it. */
  const saving = useRef(false);
  /** The names of a time in the hand, with what hangs on them. A press alone goes to that time. */
  const moveNames = (e: ReactPointerEvent, ids: string[], start: Frames) => {
    const { id: project } = api.getState().project!;
    const from = e.clientX;
    let now: Extract<Drag, { kind: "moments" }> | null = null;
    track(
      (ev) => {
        if (!now && Math.abs(ev.clientX - from) < 3) return;
        const raw = Math.max(0, start + frameAtClient(ev.clientX) - frameAtClient(from));
        const c = ctx();
        // Not to what goes along.
        const edges = (c.seq.layers ?? []).flatMap((l) => {
          const next = carried(l, ids, start + 1, 1);
          return [...(next.start === l.start ? [l.start] : []), ...(next.end === l.end ? [l.end] : [])];
        });
        const targets = [...snapTargets(c.seq, c.media, [], c.playhead), ...[...edges, ...(c.seq.moments ?? []).map((m) => m.at)].map((frame) => ({ frame, label: "" }))];
        const snap = c.snapping ? nearestSnap([raw], targets.filter((t) => t.frame !== start), c.threshold) : null;
        const at = raw + (snap?.offset ?? 0);
        now = { kind: "moments", ids, at, by: at - start, snap: snap?.target ?? null, x: ev.clientX, y: ev.clientY };
        setDrag(now);
      },
      () => {
        if (!now) return seekTimeline(start);
        if (!now.by) return setDrag(null);
        const left: Drag = { ...now, snap: null, let: true };
        setDrag(left);
        const name = ids.join(" and ");
        saving.current = true;
        void api.getState().edit({ type: "moveMoments", ids, at: now.at }, moveLabel([name], now.by, fps), `Move ${name}`, project).finally(() => {
          saving.current = false;
          setDrag((d) => (d === left ? null : d));
        });
      },
      () => setDrag(null),
    );
  };

  const onRulerPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const at = frameAtClient(e.clientX);
    if (api.getState().picking) {
      // Picking: a drag across the ruler picks a range; a plain click does nothing.
      const startX = e.clientX;
      let end = at;
      let px = 0;
      track(
        (ev) => {
          end = frameAtClient(ev.clientX);
          px = Math.abs(ev.clientX - startX);
          setPickDrag(px >= 3 ? { start: at, end, x: ev.clientX, y: ev.clientY } : null);
        },
        () => {
          setPickDrag(null);
          const target = rulerPickRange(at, end, fps, px);
          if (target && api.getState().picking) api.getState().completePick(target);
        },
        () => setPickDrag(null),
      );
      return;
    }
    if (e.shiftKey) {
      // Shift-drag marks a range that can be dragged to the Agent composer.
      setRange(null);
      setDrag({ kind: "range", start: at, end: at, x: e.clientX, y: e.clientY });
      let end = at;
      track(
        (ev) => {
          end = frameAtClient(ev.clientX);
          setDrag({ kind: "range", start: at, end, x: ev.clientX, y: ev.clientY });
        },
        () => {
          setDrag(null);
          if (Math.abs(end - at) >= 1) setRange({ start: Math.min(at, end), end: Math.max(at, end) });
        },
        () => setDrag(null),
      );
      return;
    }
    setRange(null);
    // On a moment's name it goes to that time exactly, which can be far from the pointer: only a real drag goes on from there.
    const named = (e.target as Element).closest<HTMLElement>("[data-moment]")?.dataset.at;
    if (named !== undefined && saving.current) return;
    const free = named === undefined ? [] : freeAt(api.getState().project?.sequence.moments, Number(named));
    if (free.length && !api.getState().unsupported("moveMoments")) return moveNames(e, free, Number(named));
    const from = e.clientX;
    let drags = named === undefined;
    seekTimeline(named === undefined ? at : Number(named));
    track(
      (ev) => {
        drags ||= Math.abs(ev.clientX - from) >= 3;
        if (drags) api.getState().seek(frameAtClient(ev.clientX));
      },
      () => {},
      () => {},
    );
  };

  const onPlayheadPointerDown = (e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    if (api.getState().picking) return;
    if (api.getState().playTarget === "source") api.getState().backToTimeline();
    track((ev) => api.getState().seek(frameAtClient(ev.clientX)), () => {}, () => {});
  };

  return { range, setRange, pickDrag, setPickDrag, onRulerPointerDown, onPlayheadPointerDown };
}
