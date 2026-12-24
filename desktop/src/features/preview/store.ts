import { create } from "zustand";
import { isMac } from "../../platform";
import { openSmallWindow, showEditor, type SmallWindow } from "../../adapter/host/smallWindow";

/** What stands in the picture's place, or over it. */
export interface Says {
  title: string;
  text: string;
}

/** ponytail: not on a Mac yet. There the window goes under full-screen programs, and its corners are white. */
export const canFloat = !isMac;

interface Preview {
  /** The floating preview's window, while it is open. */
  small: SmallWindow | null;
  opening: boolean;
  /** The preview's own sound is off, in the viewer and here alike. */
  muted: boolean;
  /** The live picture is the one on screen. What the viewer draws without it is copied from its own elements. */
  live: boolean;
  says: Says | null;
  /** The picture is without the film's captions: they are laid over it, as in the viewer. */
  captions: boolean;
}

export const usePreview = create<Preview>()(() => ({ small: null, opening: false, muted: false, live: false, says: null, captions: false }));
const { getState: get, setState: set } = usePreview;

const WIDTH = 480;

/** Opens the window in the film's shape: 480 wide, or as tall as that would be on its side. */
export async function openPreview(film: { width: number; height: number }): Promise<void> {
  if (!canFloat || get().small || get().opening) return;
  set({ opening: true });
  const scale = WIDTH / Math.max(film.width, film.height);
  try {
    const small = await openSmallWindow(Math.max(240, Math.round(film.width * scale)), Math.max(135, Math.round(film.height * scale)), () => set({ small: null }));
    set({ small });
  } finally {
    set({ opening: false });
  }
}

export const closePreview = () => get().small?.close();

/** The editor in front, at the same picture: both have one playhead. */
export function backToEditor(): void {
  // First the editor: with neither window there is no Tomada.
  void showEditor()
    .catch((e: unknown) => console.error("Showing the editor failed", e))
    .then(closePreview);
}
