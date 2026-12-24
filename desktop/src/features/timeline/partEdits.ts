import type { StoreApi } from "zustand";
import { clipName } from "../../domain/clips";
import { withLinked } from "../../domain/edits";
import { freeName, nameProblem, partIn, partNamed, partShift, type Part } from "../../domain/parts";
import type { Clip, Cue, Frames, Id, MediaAsset, Sequence } from "../../domain/types";
import { keyLabel } from "../../platform";
import type { EditorStore } from "../../state/store";
import { moveLabel } from "./editMath";

/* What is done to a part of the film as one, for its bar, its menu, the keys and Properties. */

type Api = StoreApi<EditorStore>;

/** The part something is in, while that is closed: a click on it then takes all of the part. */
export function closedPart(seq: Sequence, opened: string | null, group: string | undefined): string | null {
  const path = partIn(seq, group)?.path;
  return path === undefined || path === opened ? null : path;
}

/** The clips an edit by key is for: those selected, or those of the part that is. */
export const chosenClips = (s: EditorStore): Id[] => partNamed(s.project!.sequence, s.selectedPart)?.clips.map((c) => c.id) ?? s.selectedClipIds;

/** What stopped a part, by its name. */
export const stopName = (media: MediaAsset[], stop: Clip | Cue) => ("assetId" in stop ? clipName(media, stop, "A clip") : `“${stop.text}”`);

/** Ctrl+G: the selected clips, each with its sound, go as one from here on. */
export async function groupChosen(api: Api): Promise<void> {
  const s = api.getState();
  if (!s.project) return;
  const why = s.unsupported("group");
  if (why) return s.notify(why);
  if (s.selectedPart) return s.notify(`“${s.selectedPart}” is a group already.`);
  const { sequence: seq, media } = s.project;
  const clipIds = withLinked(seq, s.selectedClipIds);
  const clips = seq.clips.filter((c) => clipIds.includes(c.id));
  const count = new Set(clips.map((c) => c.linkId ?? c.id)).size;
  if (count < 2) return s.notify(`Select two or more clips to group them. ${keyLabel("Ctrl+click")} adds one.`);
  const taken = clips.find((c) => partIn(seq, c.group));
  if (taken) return s.notify(`${clipName(media, taken, "A clip")} is in the group “${partIn(seq, taken.group)!.path}”. Take it out of that first.`);
  const path = freeName(seq);
  if (await s.edit({ type: "group", path, clipIds }, `Grouped ${count} clips as ${path}`, `Group ${count} clips`)) api.getState().selectPart(path);
}

/** Ctrl+Shift+G: everything stays where it is, and goes by itself again. */
export async function takeApart(api: Api, path = api.getState().selectedPart ?? api.getState().openedPart): Promise<void> {
  const s = api.getState();
  const part = s.project && partNamed(s.project.sequence, path);
  if (!part) return s.notify("Select a group to take it apart.");
  if (await s.edit({ type: "renameGroup", path: part.path, to: null }, `Took ${part.path} apart. ${part.hidden ? "It shows again, and nothing" : "Nothing"} has moved`, `Ungroup ${part.path}`)) api.getState().selectClips(part.clips.map((c) => c.id));
}

export async function renamePart(api: Api, path: string, to: string): Promise<string | null> {
  const s = api.getState();
  const no = s.project && nameProblem(s.project.sequence, to, path);
  if (no) return no;
  const [selected, opened] = [s.selectedPart === path, s.openedPart === path];
  const why = await s.tryEdit({ type: "renameGroup", path, to }, `Named ${path} ${to}`, `Rename ${path}`);
  // Its name is all there is to know it by.
  if (!why && opened) api.getState().openPart(to);
  if (!why && selected) api.getState().selectPart(to);
  return why;
}

export async function movePart(api: Api, part: Part, wish: Frames): Promise<void> {
  const s = api.getState();
  if (!s.project || !wish) return;
  const why = s.unsupported("moveGroup") ?? (part.locked ? `“${part.path}” is locked. Unlock it to move it.` : null);
  if (why) return s.notify(why);
  const { by, stop } = partShift(s.project.sequence, part, wish);
  if (!by) return stop && s.notify(`${stopName(s.project.media, stop)} is in the way.`);
  await s.edit({ type: "moveGroup", path: part.path, delta: by }, moveLabel([part.path], by, s.project.sequence.fps), `Move ${part.path}`);
}

export function setPart(api: Api, part: Part, key: "hidden" | "locked", on: boolean): void {
  const [did, does] = key === "hidden" ? (on ? ["Hid", "Hide"] : ["Showed", "Show"]) : on ? ["Locked", "Lock"] : ["Unlocked", "Unlock"];
  void api.getState().edit({ type: "groupState", path: part.path, patch: { [key]: on } }, `${did} ${part.path}`, `${does} ${part.path}`);
}

const things = (n: number) => (n === 1 ? "the one thing" : `all ${n} things`);
/** It and what is in it, which the status says: the bar alone can't be deleted. */
export async function removePart(api: Api, part: Part): Promise<void> {
  const s = api.getState();
  if (part.locked) return s.notify(`“${part.path}” is locked. Unlock it to delete it.`);
  await s.edit({ type: "removeGroup", path: part.path }, `Deleted ${part.path} with ${things(part.count)} in it`, `Delete ${part.path}`);
}

/** Something that goes into a part or out of one. Text and graphics that are a group of the project go as that, by `group`. */
export interface Member {
  name: string;
  clipIds?: Id[];
  cueIds?: Id[];
  layerIds?: Id[];
  group?: string | undefined;
}
export function putIn(api: Api, what: Member, path: string | null): Promise<string | null> {
  const { name, group, ...ids } = what;
  const own = group?.slice(group.lastIndexOf("/") + 1);
  const op = group !== undefined && own !== undefined ? ({ type: "renameGroup", path: group, to: path === null ? own : `${path}/${own}` } as const) : ({ type: "group", path, ...ids } as const);
  const s = api.getState();
  // It goes out of the picture with it: said, or it would seem to be lost.
  const hidden = s.project && partNamed(s.project.sequence, path)?.hidden;
  return s.tryEdit(op, path === null ? `Took ${name} out of its group. It stays where it is` : `Put ${name} in ${path}${hidden ? ", which is hidden" : ""}`, path === null ? `Take ${name} out` : `Group ${name}`);
}
