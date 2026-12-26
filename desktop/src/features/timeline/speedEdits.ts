import { create, type StoreApi } from "zustand";
import { clipEnd, sequenceDuration, type EditOp } from "../../domain/edits";
import { within } from "../../domain/layers";
import { backwards, behindHold, captionInWay, groupOf, holds, lasting, percent, speedProblem, varies, type Later, type SpeedOp } from "../../domain/speed";
import { framesText } from "../../domain/time";
import type { Clip, Frames, Id } from "../../domain/types";
import type { EditorStore } from "../../state/store";

/* The changes to a clip's speed, for Properties and the clip's menu. Each says why it couldn't be done, or null. */

type Api = StoreApi<EditorStore>;

/** Whether later clips move along when one gets longer or shorter: as it was last chosen. */
export const usePush = create<{ push: boolean }>()(() => ({ push: true }));

/** How long Hold keeps a frame, in seconds: as it was last set. */
let hold = 1;
export const holdTime = () => hold;
export const setHoldTime = (s: number) => void (hold = s);

async function speed(api: Api, clip: Clip, op: Omit<SpeedOp, "type" | "clipId">, label: string, undo: string): Promise<string | null> {
  const s = api.getState();
  if (!s.project) return null;
  const edit = { type: "speed" as const, clipId: clip.id, ...op };
  return speedProblem(s.project.sequence, edit) ?? s.tryEdit(edit, label, undo);
}

export const setSpeed = (api: Api, clip: Clip, name: string, to: number, push: boolean) => speed(api, clip, { duration: lasting(clip, to), backwards: backwards(clip), push }, `Set the speed of ${name} to ${to}%`, `Set speed of ${name}`);

/** The other way round, in the time it takes now. */
export const turn = (api: Api, clip: Clip, name: string, push: boolean) =>
  speed(api, clip, { duration: clip.duration, backwards: !backwards(clip), push }, `Turned ${name} to play ${backwards(clip) ? "forwards" : "backwards"}`, `Turn ${name} round`);

/**
 * `later` moved by `by`, as edits. Groups go as groups. Between two edits nothing may lie over anything: where a group and
 * others have to pass by each other, all go past the end of the film first and come back to their places.
 */
export function shiftOps({ clips, cues, layers, groups }: Later, by: Frames, film: Frames): EditOp[] {
  if (!by) return [];
  const alone = <T extends { group?: string }>(all: readonly T[]) => all.filter((o) => !groups.some((g) => within(o.group, g)));
  const clipIds = alone(clips).map((c) => c.id);
  const spoken = alone(cues);
  const move = (delta: Frames): EditOp[] => [...(clipIds.length ? [{ type: "move" as const, clipIds, delta }] : []), ...groups.map((path) => ({ type: "moveGroup" as const, path, delta }))];
  const beside: EditOp[] = [
    // The furthest first, so that none comes over the next on the way.
    ...spoken.sort((a, b) => (b.start - a.start) * Math.sign(by)).map((c) => ({ type: "cueTime" as const, cueId: c.id, start: c.start + by, end: c.end + by, by })),
    ...alone(layers).map((l) => ({ type: "layers" as const, ids: [l.id], act: { do: "shift" as const, by } })),
  ];
  // Captions can go on after the last clip.
  const away = Math.max(film, ...cues.map((c) => c.end)) + Math.abs(by);
  return groups.length && clipIds.length + spoken.length + groups.length > 1 ? [...move(away), ...beside, ...move(by - away)] : [...move(by), ...beside];
}

export async function setLength(api: Api, clip: Clip, name: string, frames: Frames, push: boolean): Promise<string | null> {
  const says = `Made ${name} ${framesText(frames)} long`;
  if (!holds(clip)) return speed(api, clip, { duration: frames, backwards: backwards(clip), push }, says, `Set length of ${name}`);
  const s = api.getState();
  const seq = s.project?.sequence;
  if (!seq) return null;
  const by = frames - clip.duration;
  const trim: EditOp = { type: "trim", clipId: clip.id, edge: "end", delta: by };
  const later = push ? behindHold(seq, clip) : null;
  const inWay = later && captionInWay(seq, later, by);
  if (inWay) return inWay;
  const move = later ? shiftOps(later, by, sequenceDuration(seq)) : [];
  const next = Math.min(...seq.clips.filter((c) => c.trackId === clip.trackId && c.start >= clipEnd(clip)).map((c) => c.start));
  if (!push && clip.start + frames > next) return "The next clip is in the way. Let the later clips move along.";
  // Out of the way first, or up to it after.
  return s.tryEdit({ type: "batch", ops: by > 0 ? [...move, trim] : [trim, ...move] }, says, `Set length of ${name}`);
}

/** The frame at the playhead stands still for `holdTime`, and is what is selected then. */
export async function holdAt(api: Api, clip: Clip, name: string): Promise<string | null> {
  const s = api.getState();
  if (!s.project) return null;
  const at = s.frame;
  const why = await s.tryEdit({ type: "hold", clipId: clip.id, at, duration: Math.max(1, Math.round(hold * s.project.sequence.fps)) }, `Held a frame of ${name} for ${hold} s`, `Hold a frame of ${name}`);
  const made = api.getState().project?.sequence.clips.find((c) => c.trackId === clip.trackId && c.start === at && holds(c));
  if (!why && made) api.getState().selectClips([made.id]);
  return why;
}

/** What the clip's menu can do to `ids`: to one clip, with its sound; of a picture that has it. */
export function speedTarget(api: Api, ids: readonly Id[]): Clip | null {
  const seq = api.getState().project?.sequence;
  const clips = seq?.clips.filter((c) => ids.includes(c.id)) ?? [];
  const picture = clips.find((c) => seq?.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V")) ?? clips[0];
  if (!seq || !picture || picture.still || picture.text) return null;
  const group = groupOf(seq, picture).map((c) => c.id);
  return clips.every((c) => group.includes(c.id)) ? picture : null;
}
export const isAt = (c: Clip, to: number) => !holds(c) && !varies(c) && percent(c) === to;
