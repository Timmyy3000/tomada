import type { RecentProject } from "../../domain/types";
import { kindOf, PROJECT_FILE } from "../../adapter/probe";

export type DragVerdict =
  | { kind: "media"; count: number; noun: string; names: string[]; hasVideo: boolean }
  | { kind: "project" }
  | { kind: "invalid"; message: string };

const MIXED = "Open one project or choose media files.";

function nounFor(kinds: string[]): string {
  const n = kinds.length;
  if (kinds.every((k) => k === "video")) return n === 1 ? "video" : "videos";
  return n === 1 ? "file" : "files";
}

/** Decide what a set of chosen or dropped files means on Home. */
export function classifyFiles(files: { name: string; type: string }[]): DragVerdict {
  const projects = files.filter((f) => PROJECT_FILE.test(f.name));
  const media = files.filter((f) => !PROJECT_FILE.test(f.name) && kindOf(f));
  if (projects.length > 1 || (projects.length === 1 && files.length > 1)) return { kind: "invalid", message: MIXED };
  if (projects.length === 1) return { kind: "project" };
  if (media.length === 0) return { kind: "invalid", message: "None of these files can be imported. Choose video, audio or image files." };
  const kinds = media.map((f) => kindOf(f) ?? "file");
  return { kind: "media", count: media.length, noun: nounFor(kinds), names: media.map((f) => f.name), hasVideo: kinds.includes("video") };
}

/**
 * During a drag browsers expose only MIME types, not names. A .toma file has no
 * MIME type, so an untyped item is treated as a possible project file.
 */
export function classifyDrag(dt: DataTransfer): DragVerdict {
  const items = Array.from(dt.items ?? []).filter((i) => i.kind === "file");
  const named = Array.from(dt.files ?? []);
  if (named.length > 0) return classifyFiles(named);
  if (items.length === 0) return { kind: "media", count: 0, noun: "files", names: [], hasVideo: false };
  const kinds = items.map((i) => kindOf({ name: "", type: i.type }));
  const unknown = kinds.filter((k) => k === null).length;
  if (unknown > 1 || (unknown === 1 && items.length > 1)) return { kind: "invalid", message: MIXED };
  if (unknown === 1) return { kind: "project" };
  const ks = kinds as string[];
  return { kind: "media", count: items.length, noun: nounFor(ks), names: [], hasVideo: ks.includes("video") };
}

/** When a project was last opened, or, where that isn't known, last changed. */
export const lastUsed = (r: Pick<RecentProject, "openedAt" | "modifiedAt">): number => r.openedAt || r.modifiedAt;

const fileOf = (r: RecentProject) => r.path.split(/[\\/]/).pop()!;

/** Whether `words` are in what a card says, or in the name of its file. */
export const matches = (r: RecentProject, words: string): boolean => [r.name, r.folder, fileOf(r)].some((t) => t.toLowerCase().includes(words));

/** What tells projects of one name apart, by id: the folder, or the file's name where they are in one folder. */
export function toldApart(recents: readonly RecentProject[]): Map<string, string> {
  const by = (of: (r: RecentProject) => string) => {
    const groups = new Map<string, number>();
    for (const r of recents) groups.set(of(r), (groups.get(of(r)) ?? 0) + 1);
    return (r: RecentProject) => groups.get(of(r))! > 1;
  };
  const [name, place] = [by((r) => r.name.toLowerCase()), by((r) => `${r.name}\n${r.folder}`.toLowerCase())];
  return new Map(recents.filter(name).map((r) => [r.id, place(r) ? fileOf(r) : r.folder]));
}

/** "Today", "Yesterday", "3 days ago", or a short date. */
export function relativeDay(at: number, now = Date.now()): string {
  const day = (t: number) => {
    const d = new Date(t);
    return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;
  };
  const diff = day(now) - day(at);
  if (diff <= 0) return "Today";
  if (diff === 1) return "Yesterday";
  if (diff < 7) return `${diff} days ago`;
  return new Date(at).toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
    ...(new Date(at).getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" as const }),
  });
}
