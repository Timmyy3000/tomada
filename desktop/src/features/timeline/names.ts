import { clipName } from "../../domain/clips";
import { framesText, formatTimecode } from "../../domain/time";
import { formatSeconds } from "./editMath";
import type { Frames, Id, Project } from "../../domain/types";

/** The names of some clips, each once. */
export function namesOf(project: Project, ids: Id[]): string[] {
  const names = new Set<string>();
  for (const c of project.sequence.clips) if (ids.includes(c.id)) names.add(clipName(project.media, c));
  return [...names];
}
/** One clip by its name, several by how many. */
export const who = (names: string[]) => (names.length === 1 ? names[0]! : `${names.length} clips`);

/** A time to the frame, as short as it can be: "0:45.18", "1:02:05.03". */
export function clock(f: Frames, fps: number): string {
  const [h, m, s, frames] = formatTimecode(f, fps).split(":");
  return `${Number(h) ? `${Number(h)}:${m}` : Number(m)}:${s}.${frames}`;
}

/** By how much, as it is said while something is dragged: "+1.2 s", "−6 frames", and "0" where it was. */
export function byHow(delta: Frames, fps: number): string {
  if (delta === 0) return "0";
  const n = Math.abs(delta);
  return `${delta > 0 ? "+" : "\u2212"}${n < fps ? framesText(n) : formatSeconds(n, fps)}`;
}

/** What a move says: by how much, and where it starts then. */
export const movedBy = (start: Frames, delta: Frames, fps: number) => (delta === 0 ? { says: `Starts ${clock(start, fps)}` } : { says: byHow(delta, fps), detail: `starts ${clock(start, fps)}` });
/** What a trimmed edge says: where it is now, and how long that leaves it. */
export const trimmedTo = (edge: "start" | "end", start: Frames, end: Frames, delta: Frames, fps: number) => ({
  says: `${edge === "start" ? "Starts" : "Ends"} ${clock(edge === "start" ? start : end, fps)}`,
  detail: `${formatSeconds(end - start, fps)} long${delta ? `, ${byHow(edge === "start" ? -delta : delta, fps)}` : ""}`,
});
/** What a stretch of time says: its length, and from where to where. */
export const spanOf = (a: Frames, b: Frames, fps: number) => ({ says: formatSeconds(Math.abs(b - a), fps), detail: `${clock(Math.min(a, b), fps)} to ${clock(Math.max(a, b), fps)}` });
