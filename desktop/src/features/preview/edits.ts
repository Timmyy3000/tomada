import { useEffect } from "react";
import { create } from "zustand";
import type { Frames } from "../../domain/types";
import { useEditorApi } from "../../state/store";

/** Something an agent changed while the film was open here: where in the film, and what. */
export interface Edit {
  n: number;
  from: Frames;
  to: Frames;
  /** Who did what: "Claude moved “Counter” 0.6 s later". */
  says: string;
  /** When, in ms. */
  at: number;
}

interface Edits {
  /** The newest last. ponytail: where each was when it came; a later edit before it in the film doesn't move it. */
  list: readonly Edit[];
  /** What the floating preview says of the newest: that it is there, or, gone to, the way `back`. */
  note: { edit: Edit; back?: Frames } | null;
}

const MOST = 40;
export const useEdits = create<Edits>()(() => ({ list: [], note: null }));
const { getState: get, setState: set } = useEdits;
let n = 0;

export function forgetEdits(): void {
  if (get().list.length || get().note) set({ list: [], note: null });
}

/** One came in. `playhead`: someone looking at the very place sees it change, and needs no telling. */
export function addEdit(edit: Omit<Edit, "n" | "at">, playhead: Frames): void {
  const e = { ...edit, n: ++n, at: Date.now() };
  set((s) => ({ list: [...s.list, e].slice(-MOST), note: playhead >= e.from && playhead < e.to ? s.note : { edit: e } }));
}

/** What the note says ends by itself: once the film gets to the edit, or leaves the one gone to. */
export function useNoteEnds(): void {
  const api = useEditorApi();
  useEffect(
    () =>
      api.subscribe((s, was) => {
        const { note } = get();
        if (!note || s.frame === was.frame) return;
        const fps = s.project?.sequence.fps ?? 30;
        const { from, to } = note.edit;
        if (note.back === undefined ? s.frame >= from && s.frame < to : s.frame < from - fps || s.frame > to + fps) set({ note: null });
      }),
    [api],
  );
}

/** Goes to the edit, or back to where the film was. */
export function useGoToEdit(): () => void {
  const api = useEditorApi();
  return () => {
    const { note } = get();
    if (!note) return;
    const { frame, seek } = api.getState();
    // First what is said: going there is what ends "New edit at".
    set({ note: note.back === undefined ? { edit: note.edit, back: frame } : null });
    seek(note.back ?? note.edit.from);
  };
}

/** The edit marked at `frame`, `near` it, the newest where there are several. */
export const editAt = (list: readonly Edit[], frame: Frames, near: Frames): Edit | undefined => list.findLast((e) => frame >= e.from - near && frame <= e.to + near);

/** "just now", "4 minutes ago". */
export function ago(ms: number): string {
  const min = Math.floor(ms / 60_000);
  const say = (count: number, what: string) => `${count} ${what}${count === 1 ? "" : "s"} ago`;
  return min < 1 ? "just now" : min < 60 ? say(min, "minute") : say(Math.floor(min / 60), "hour");
}
