import type { Id } from "./types";

/*
 * Versions of a film. The engine calls them branches: names for lines of edits in one project file, `main` from the start.
 * Here each version that isn't main has an id of its own beside the file's, so everything kept by a project's id (what is
 * open, where Undo stops, an edit on its way) belongs to one version, and none of it can land in another.
 */

export const MAIN = "main";

/** One version, as the menu lists it. */
export interface FilmVersion {
  /** The engine's name for it, which never changes. */
  name: string;
  /** What people call it. */
  title: string;
  /** Its newest step, and the one it began from. */
  tip: number;
  origin: number;
  /** The newest step: when (ms), whose, and what it did. Older projects don't say. */
  at?: number;
  author?: string;
  label?: string;
  /** Nothing was done in it yet: when and whose are of its making. */
  fresh?: true;
}

/** Something that happened to a version, and who did it. `own`: this app, by the person's hand. */
export interface VersionNews {
  version: FilmVersion;
  what: "made" | "changed" | "renamed";
  author?: string;
  own: boolean;
}

// No file on Windows has a "?" in its name, and no name of a version has anything a path would mind.
const MARK = "?version=";
const SPLIT = /^(.*)\?version=([\w-]+)$/s;

/*
 * A scene that is open has an id of its own as well, for the same reason: what is typed, undone or on its way in it can't
 * land in the film or in another scene.
 */
const SCENE = /^(.*)\?scene=([^?]+)$/s;
/** The id of the film a scene is in; of the film itself, its own. */
export const filmOf = (id: Id): Id => SCENE.exec(id)?.[1] ?? id;
/** The scene an id is of; null for the film. */
export const sceneOf = (id: Id): Id | null => {
  const name = SCENE.exec(id)?.[2];
  return name === undefined ? null : decodeURIComponent(name);
};
/** The id of a scene of the film that `id` is of, or is in; null: of the film. */
export const sceneId = (id: Id, scene: Id | null): Id => (scene === null ? filmOf(id) : `${filmOf(id)}?scene=${encodeURIComponent(scene)}`);

/** The project file of an id, whichever version or scene it names. */
export const fileOf = (id: Id): Id => SPLIT.exec(filmOf(id))?.[1] ?? filmOf(id);
export const versionOf = (id: Id): string => SPLIT.exec(filmOf(id))?.[2] ?? MAIN;
/** The id of a version of the file that `id` is of. */
export const versionId = (id: Id, name: string): Id => (name === MAIN ? fileOf(id) : `${fileOf(id)}${MARK}${name}`);

export const TITLE_MOST = 60;
/** What a version is called: its title, else its name as words. */
export const titleOf = (name: string, title?: string | null): string => {
  if (title?.trim()) return title.trim();
  if (name === MAIN) return "Main version";
  const words = name.replace(/[-_]+/g, " ").trim();
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : name;
};

/** A name for the engine out of what the person typed: its plain letters, and a number where that is taken. */
export function nameFor(title: string, taken: readonly string[]): string {
  const plain = title.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 48) || "version";
  const used = new Set(taken.map((n) => n.toLowerCase()));
  for (let n = 1; ; n++) {
    const name = n === 1 ? plain : `${plain}-${n}`;
    if (!used.has(name)) return name;
  }
}

/** "Version 2", or the next number that no version has. */
export function nextTitle(versions: readonly FilmVersion[]): string {
  const used = new Set(versions.map((v) => v.title.toLowerCase()));
  for (let n = 2; ; n++) if (!used.has(`version ${n}`)) return `Version ${n}`;
}
