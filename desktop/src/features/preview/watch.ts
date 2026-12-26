import type { Watch } from "../../adapter/host/host";
import { formatCompact } from "../../domain/time";
import { sequenceDuration } from "../../domain/edits";
import type { StoreApi } from "zustand";
import type { EditorStore } from "../../state/store";
import { openPreview, usePreview } from "./store";

const PLAIN = { width: 1280, height: 720 };

/**
 * An agent asked for a film to be watched: it opens in the floating preview, and the editor stays where it is. `id` is null
 * for a file that can't be opened here. A film the person has open is never closed for another one.
 */
export async function watchFilm(api: StoreApi<EditorStore>, id: string | null, { at, alone }: Watch): Promise<{ shown: boolean; says: string }> {
  const open = () => (api.getState().screen === "editor" ? api.getState().project : null);
  const other = open();
  if (other && other.id !== id) return { shown: false, says: `Tomada has another film open, “${other.name}”, and shows one at a time. Nothing was changed. Ask the person to close it first, then open this one.` };
  if (!other && id !== null) await api.getState().openProject(id);
  const film = open();
  if (!film || film.id !== id) {
    const why = api.getState().homeError ?? "It isn’t a project Tomada can open.";
    if (alone) await openPreview(PLAIN, { title: "The film didn’t open", text: why });
    return { shown: false, says: `The film didn’t open. ${why}` };
  }
  const { fps, frame } = film.sequence;
  if (at !== null) api.getState().seek(Math.min(Math.round(at * fps), Math.max(0, sequenceDuration(film.sequence) - 1)));
  await openPreview(frame);
  if (!usePreview.getState().small) return { shown: false, says: "The small window didn’t open." };
  return { shown: true, says: `“${film.name}” is open in Tomada’s small window, at ${formatCompact(api.getState().frame, fps)}. Nothing plays until the person presses Play.` };
}
