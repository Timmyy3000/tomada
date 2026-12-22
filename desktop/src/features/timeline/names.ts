import { clipName } from "../../domain/clips";
import { formatTimecode } from "../../domain/time";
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
