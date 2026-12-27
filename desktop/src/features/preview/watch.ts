import type { Watch } from "../../adapter/host/host";
import { isElsewhere } from "../../adapter/projects";
import { formatCompact } from "../../domain/time";
import { sequenceDuration } from "../../domain/edits";
import { fileOf, MAIN, titleOf, versionOf } from "../../domain/versions";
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
  // A film further down in the workspace can carry its whole path once it is open.
  const its = ({ id }: { id: string }) => (isElsewhere(id) ? (api.getState().client.projectAt?.(fileOf(id)) ?? fileOf(id)) : fileOf(id));
  const other = open();
  if (other && its(other) !== id) return { shown: false, says: `Tomada has another film open, “${other.name}”, and shows one at a time. Nothing was changed. Ask the person to close it first, then open this one.` };
  // What the person fills in at Home would be gone.
  if (!other && !alone && document.querySelector('[role="dialog"][aria-modal]')) return { shown: false, says: "The person has a window open in Tomada that waits for them. Nothing was changed. Ask them to finish it, then open the film again." };
  if (!other && id !== null) await api.getState().openProject(id);
  const film = open();
  if (!film || its(film) !== id) {
    const why = api.getState().homeError ?? "It isn’t a project Tomada can open.";
    if (alone) await openPreview(PLAIN, { title: "The film didn’t open", text: why });
    return { shown: false, says: `The film didn’t open. ${why}` };
  }
  const { fps, frame } = film.sequence;
  // A source file in the viewer has a playhead of its own.
  if (at !== null && api.getState().playTarget === "source") api.getState().backToTimeline();
  if (at !== null) api.getState().seek(Math.min(Math.round(at * fps), Math.max(0, sequenceDuration(film.sequence) - 1)));
  await openPreview(frame);
  if (!usePreview.getState().small) return { shown: false, says: "The small window didn’t open." };
  const version = versionOf(film.id);
  // The one they had open stays open: who asked must know that it isn't main.
  const which = version === MAIN ? "" : ` in its version “${titleOf(version, api.getState().versions.find((v) => v.name === version)?.title)}” (branch ${version})`;
  return { shown: true, says: `“${film.name}” is open${which} in Tomada’s small window, at ${formatCompact(api.getState().frame, fps)}.${api.getState().playing ? "" : " Nothing plays until the person presses Play."}` };
}
