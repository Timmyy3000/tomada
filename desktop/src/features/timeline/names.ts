import { clipName } from "../../domain/clips";
import type { Id, Project } from "../../domain/types";

/** The names of some clips, each once. */
export function namesOf(project: Project, ids: Id[]): string[] {
  const names = new Set<string>();
  for (const c of project.sequence.clips) if (ids.includes(c.id)) names.add(clipName(project.media, c));
  return [...names];
}
/** One clip by its name, several by how many. */
export const who = (names: string[]) => (names.length === 1 ? names[0]! : `${names.length} clips`);
