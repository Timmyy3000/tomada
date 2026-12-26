import { useState, type PointerEvent as ReactPointerEvent } from "react";
import type { StoreApi } from "zustand";
import type { Frames } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { rulerPickRange } from "./trackStyle";
import { track } from "./track";
import type { At, Drag } from "./useClipDrag";

export interface Span {
  start: Frames;
  end: Frames;
}

/** The pointer on the ruler and the playhead: seek, mark a range (Shift), or pick one for the Agent. */
export function useRulerDrag(api: StoreApi<EditorStore>, fps: number, frameAtClient: (clientX: number) => Frames, setDrag: (drag: Drag | null) => void) {
  const [range, setRange] = useState<Span | null>(null);
  const [pickDrag, setPickDrag] = useState<(Span & At) | null>(null);

  const seekTimeline = (f: Frames) => {
    const s = api.getState();
    if (s.playTarget === "source") s.backToTimeline();
    api.getState().seek(f);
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
