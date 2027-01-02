import { Channel, convertFileSrc, invoke, isTauri as tauriRuntime } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { documentDir, homeDir } from "@tauri-apps/api/path";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { copyFile, exists, mkdir, open as openFile, readDir, stat, type FileHandle } from "@tauri-apps/plugin-fs";
import { devApp } from "../../devApp";
import type { ChatProgram, FolderProblem } from "../client";
import type { OutsideMedia } from "../engine/engineClient";
import type { PreviewFile, PreviewFolder } from "../engine/previewStore";
import { isRenderScrap } from "../engine/paths";
import { baseName, joinNative, relativeToRoot, safeFileName, stripVerbatimPrefix, toEngineRelative, uniqueName } from "./paths";

/**
 * The desktop host: native dialogs, workspace files and playable URLs. Only
 * this module and the transport touch `@tauri-apps/*`; the UI reaches the
 * engine through `TomadaClient`.
 *
 * The workspace is a folder the user owns (default `Documents/Tomada`).
 * It must live outside any checkout or build folder, and nothing here deletes
 * from it: media is copied in, never moved or overwritten.
 */

export const MEDIA_DIR = "media";
export const DEFAULT_WORKSPACE_NAME = "Tomada";
/** What the engine imports: the same list as its own (src/media.rs). */
export const MEDIA_EXTENSIONS = ["mp4", "mov", "m4v", "mkv", "webm", "wav", "m4a", "mp3", "flac", "aac", "ogg", "png", "jpg", "jpeg", "webp"] as const;
const LAST_WORKSPACE_KEY = "tomada.host.lastWorkspace";

export function isTauri(): boolean {
  try {
    return tauriRuntime();
  } catch {
    return false;
  }
}

/** `Documents/Tomada` for this user. Statically in fs and asset scope, so it works without a dialog. */
export async function defaultWorkspace(): Promise<string> {
  if (devApp) return devApp.workspace;
  return joinNative(await documentDir(), DEFAULT_WORKSPACE_NAME);
}

/** The person's own folder: C:\\Users\\Anna, /Users/anna. */
export const homeFolder = (): Promise<string> => homeDir();

/** Create the workspace and its media folder if they're missing. Never removes anything. */
export async function ensureWorkspace(root: string): Promise<void> {
  const folder = stripVerbatimPrefix(root);
  try {
    await mkdir(joinNative(folder, MEDIA_DIR), { recursive: true });
  } catch (e) {
    const there = await stat(folder).catch(() => null);
    if (there && !there.isDirectory) throw new Error(`Tomada keeps your projects in a folder called ${baseName(folder)}, but a file has that name: ${folder}. Rename or move the file, then start Tomada again.`);
    throw e;
  }
}

/**
 * Ask for a workspace folder. Picking it through the dialog adds it (recursively)
 * to the fs and asset-protocol scopes until the app closes. Remembers the choice.
 */
export async function pickWorkspace(): Promise<string | null> {
  const picked = await openDialog({
    directory: true,
    recursive: true,
    multiple: false,
    title: "Choose a Tomada workspace folder",
    defaultPath: lastWorkspace() ?? (await defaultWorkspace()),
  });
  if (typeof picked !== "string") return null;
  rememberWorkspace(picked);
  return picked;
}

/** Ask for files, several at once. Picking a file adds it to the fs scope. */
async function pickFiles(title: string, name: string, extensions: string[]): Promise<string[]> {
  const picked = await openDialog({ multiple: true, directory: false, title, filters: [{ name, extensions }] });
  if (picked === null) return [];
  return Array.isArray(picked) ? picked : [picked];
}
/** Ask for media files, so they can be copied in. */
export const pickMedia = (): Promise<string[]> => pickFiles("Choose media", "Video, sound and images", [...MEDIA_EXTENSIONS]);

/** A native refusal is a plain sentence, thrown as text: an Error, as everything here expects. */
const ask = <T>(command: string, args?: Record<string, unknown>): Promise<T> => invoke<T>(command, args).catch((e: unknown) => Promise.reject(e instanceof Error ? e : new Error(String(e))));

/** Ask for a project file: its path, or null when cancelled. Picking one lets the app open it (src-tauri/src/projects.rs). */
export const pickProject = (): Promise<string | null> => ask("pick_project");

/** Ask for projects to bring in. Picking one lets the engine look at it (src-tauri/src/bring.rs); none is opened by it. */
export const pickProjects = (): Promise<string[]> => ask("pick_projects");
/** Let the engine look at a project for bringing it in. False: it is on another computer, and isn't `ticked` yet. */
export const lookAtProject = (path: string, ticked: boolean): Promise<boolean> => ask("look_at_project", { path, ticked });
/** Let it read these files too, which it has said that project plays. */
export const allowFootage = (project: string, files: string[]): Promise<void> => ask("allow_footage", { project, files });
/** These projects are in, or stay out: the engine can read nothing of them any more. Without any named: of none. */
export const projectsDone = (projects?: string[]): Promise<void> => ask("projects_done", { projects });

/** Give the app access to a project the user chose, now or earlier, and its real path. Any other is refused. */
export const openChosenProject = (path: string): Promise<string> => ask("open_chosen_project", { path });
/** The same access to one chosen before, for a look at it: it isn't opened, and keeps its place in Recent. */
export const lookAtChosenProject = (path: string): Promise<string> => ask("look_at_chosen_project", { path });

/** When each project file was last changed (ms); null for one that isn't there, or doesn't say in time. */
export const projectFiles = (paths: string[]): Promise<(number | null)[]> => ask("project_files", { paths });

/** The projects chosen outside the workspace, newest first; `present` when the file is there now. */
export const recentProjects = (): Promise<{ path: string; opened: number; present: boolean }[]> => ask("recent_projects");
export const forgetProject = (path: string): Promise<void> => ask("forget_project", { path });
/** Undo of forgetProject, in the same run. */
export const restoreProject = (path: string): Promise<void> => ask("restore_project", { path });

/** Whether a project's media is found from its own folder, or from the workspace's; null when that was never noted. */
export const projectRooted = (path: string): Promise<boolean | null> => ask("project_rooted", { path });
/** Note it. What was noted stays, unless the project was just `made`: another of that name was there before. */
export const rootProject = (path: string, own: boolean, made = false): Promise<void> => ask("root_project", { path, own, made });

/** The folder new projects go to, when the user chose one. */
export const newProjectsFolder = (): Promise<string | null> => ask<string | null>("new_projects_folder").catch(() => null);
export const pickNewProjectsFolder = (): Promise<string | null> => ask("pick_new_projects_folder");
export const resetNewProjectsFolder = (): Promise<void> => ask("reset_new_projects_folder");
/** Ask for the folder of one new project. Null when cancelled. */
export const pickProjectFolder = (): Promise<string | null> => ask("pick_project_folder");
/** New projects go to `folder`, picked just now, from here on. */
export const useForNewProjects = (folder: string): Promise<void> => ask("use_for_new_projects", { folder });
/** Why a project called `name` can't be made in `folder`; null when it can. */
export const folderProblem = (folder: string, name: string): Promise<FolderProblem | null> => ask("folder_problem", { folder, name });

/** A film an agent asked to be shown in the floating preview alone (src-tauri/src/watch.rs). */
export interface Watch {
  ask: string;
  /** Seconds from its start. */
  at: number | null;
  /** The editor's window is out of sight: only the small one can say something. */
  alone: boolean;
}

/** What became of it: the command that asked reads this. */
export const answerWatch = (ask: string, shown: boolean, says: string): Promise<void> => invoke("watch_answer", { answer: { ask, shown, says } });

/** Calls `open` with each project Windows hands to the app (a double-click, or "Open with") until `signal` aborts. */
export async function onProjectFromSystem(open: (path: string, watch: Watch | null) => void, signal: AbortSignal): Promise<void> {
  // Taking one is final, so a listener that is over must leave it for the next.
  const take = async (): Promise<void> => {
    while (!signal.aborted) {
      const next = await ask<{ path: string; watch: Watch | null } | null>("take_opened_project").catch(() => null);
      if (!next) return;
      open(next.path, next.watch);
    }
  };
  const stop = await listen("tomada://open-project", () => void take());
  if (signal.aborted) return stop();
  signal.addEventListener("abort", stop);
  void take(); // the one the app was started with
}

/** A film's review notes as they are on the disk, and the answers among `waiting` that are there (src-tauri/src/review.rs). `text` is null for what has the stamp `known`. */
export const reviewLook = (film: string, known: string | null, waiting: string[]): Promise<{ folder: string; stamp: string | null; text: string | null; answers: Record<string, string> }> =>
  invoke("review_look", { film, known, waiting });
/** Writes them, and says their new stamp; null when somebody else wrote since `base`. */
export const reviewWrite = (film: string, base: string | null, text: string): Promise<string | null> => invoke("review_write", { film, base, text });
export const reviewPicture = (film: string, name: string, jpeg: number[]): Promise<void> => invoke("review_picture", { film, name, jpeg });

/** Select a file or folder of the workspace in Explorer; anything outside it is refused (src-tauri/src/reveal.rs). */
export const revealPath = (path: string): Promise<void> => invoke("reveal_path", { path });

/** Play an MP4 of the workspace in the default player; anything else is refused. */
export const playVideo = (path: string): Promise<void> => invoke("play_video", { path });

/** Playing video without the graphics card: chosen for the next start, and what this run plays with. Null where there is no such choice. */
export const videoSetting = (): Promise<{ saved: boolean; now: boolean } | null> => (isTauri() ? ask<{ saved: boolean; now: boolean } | null>("video_setting").catch(() => null) : Promise.resolve(null));
export const setVideoSetting = (withoutCard: boolean): Promise<void> => ask("set_video_setting", { withoutCard });

/** Show the folder of the app's own log in Explorer (src-tauri/src/log.rs). */
export const openLogFolder = (): Promise<void> => ask("open_log_folder");

/** Open the page of a release of Tomada in the person's browser (src-tauri/src/reveal.rs, which knows the address). */
export const openReleasePage = (version: string): Promise<void> => ask("open_release_page", { version });
/** Has the person's own browser download a version's installer for this computer: straight away, without a page. */
export const openDownload = (version: string): Promise<void> => ask("open_download", { version });

/** Pages of the chat's providers, and our form for a bug (src-tauri/src/help.rs, which knows their addresses). */
export type Page = "claude-plans" | "claude-help" | "codex-plans" | "codex-help" | "telemetry" | "report";
/** A Mac's own Help menu asks for one of the app's windows. */
export const onHelpMenu = (then: (what: "chat" | "shortcuts") => void): (() => void) => {
  if (!isTauri()) return () => {};
  const on = import("@tauri-apps/api/event").then(({ listen }) => listen<"chat" | "shortcuts">("tomada://help", (e) => then(e.payload)));
  return () => void on.then((off) => off());
};
export const openPage = (name: Page): Promise<void> => ask("open_page", { name });

/** Whether Claude Code or Codex is on this computer, and signed in, by its own exit code. */
export const chatProgram = (provider: "claude" | "codex"): Promise<ChatProgram> => ask("chat_program", { provider });

/** Why an update from inside the app didn't work (src-tauri/src/update.rs). */
export type UpdateProblem = "offline" | "missing" | "wrong" | "refused" | "full" | "stopped";
/** Whether this Tomada can update itself: an installed one that knows whose signature to ask for. */
export const updatePossible = (): Promise<boolean> => (isTauri() ? invoke<boolean>("update_possible").catch(() => false) : Promise.resolve(false));
/** Downloads the installer of a version and checks it. Rejects with an UpdateProblem. Nothing is installed yet. */
export function updateDownload(version: string, onPercent: (n: number) => void): Promise<void> {
  const on = new Channel<number>();
  on.onmessage = onPercent;
  return invoke("update_download", { version, on });
}
export const updateStop = (): Promise<void> => invoke("update_stop");
/** Closes Tomada, installs what was downloaded and opens it again. Comes back, rejecting, only when Windows refused. */
export const updateInstall = (): Promise<void> => invoke("update_install");

/** The parts of Tomada that use this computer, and what each does (src-tauri/src/usage.rs). */
export type UsagePart = "window" | "engine" | "video" | "agent";
/**
 * Of the whole computer: `processor`, `card` and `load` in percent, memory in bytes. `cards` and `card` are null where
 * Windows doesn't count what the graphics cards do. A card without an `of` works in the computer's memory.
 */
export interface Usage {
  parts: Partial<Record<UsagePart, { processor: number; memory: number; card: number | null }>>;
  memory: number;
  cards: { id: string; name: string; load: number; memory: number; of: number | null }[] | null;
}
/** What Tomada uses now, since it was last asked. Null while its window is minimised. */
export const usage = (): Promise<Usage | null> => ask("usage");
/** No more questions: the native side lets go of what it counts with. */
export const usageDone = (): Promise<void> => ask<void>("usage_done").catch(() => {});

/** Show the workspace folder in Explorer. */
export const showWorkspace = (): Promise<void> => invoke("show_workspace");

/** `*.toma` files at the top of the workspace, as engine-relative paths, sorted. */
export async function listProjects(root: string): Promise<string[]> {
  // Tomada Dev lists its workspace's projects at any depth (src-tauri/src/dev_app.rs).
  if (devApp) return invoke("dev_projects");
  const entries = await readDir(stripVerbatimPrefix(root));
  return entries
    .filter((e) => e.isFile && /\.toma$/i.test(e.name))
    .map((e) => toEngineRelative(e.name))
    .sort((a, b) => a.localeCompare(b));
}

let importQueue: Promise<unknown> = Promise.resolve();

/**
 * Engine-relative path (forward slashes) for a file the user picked. A file
 * already inside the workspace is used where it is. One outside is copied into
 * `media/`: an existing file with the same name and identical bytes is reused,
 * otherwise the first free name ("clip-1.mp4", ...) is taken. Nothing is
 * overwritten. Calls run one at a time so two imports can't pick the same name.
 */
export function ensureInWorkspace(root: string, absPath: string): Promise<string> {
  const run = importQueue.then(() => importOne(stripVerbatimPrefix(root), stripVerbatimPrefix(absPath)));
  importQueue = run.catch(() => {});
  return run;
}

async function importOne(root: string, src: string): Promise<string> {
  const inside = relativeToRoot(root, src);
  if (inside !== null) return toEngineRelative(inside);

  const mediaDir = joinNative(root, MEDIA_DIR);
  await mkdir(mediaDir, { recursive: true });

  let reuse = false;
  const name = await uniqueName(safeFileName(baseName(src)), async (candidate) => {
    const dest = joinNative(mediaDir, candidate);
    if (!(await exists(dest))) return false;
    if (await sameContent(src, dest)) {
      reuse = true;
      return false;
    }
    return true;
  });
  if (!reuse) await copyFile(src, joinNative(mediaDir, name));
  return toEngineRelative(`${MEDIA_DIR}/${name}`);
}

/**
 * Make sure the workspace's exports folder exists and return a free path in it
 * for `fileName`, relative to the root ("exports/First cut.mp4", then
 * "exports/First cut-1.mp4", ...). Nothing is overwritten. Exports stay in the
 * workspace because the app may only write there.
 */
export async function prepareExport(root: string, dir: string, fileName: string): Promise<string> {
  const folder = joinNative(stripVerbatimPrefix(root), dir);
  await mkdir(folder, { recursive: true });
  const name = await uniqueName(safeFileName(fileName), (candidate) => exists(joinNative(folder, candidate)));
  return toEngineRelative(`${dir}/${name}`);
}

/**
 * Delete what an export engine stopped mid-render left beside `rel` (relative to the root): the engine renders to
 * ".<name>.<pid>-<n>.tmp" and ".<name>.<pid>-<n>.side.tmp" and renames into place only at the end. Only those names.
 */
export async function removeExportScraps(root: string, rel: string): Promise<void> {
  const path = toEngineRelative(rel);
  const slash = path.lastIndexOf("/");
  const folder = joinNative(stripVerbatimPrefix(root), slash < 0 ? "" : path.slice(0, slash));
  const name = path.slice(slash + 1);
  for (const e of await readDir(folder)) if (e.isFile && isRenderScrap(e.name, name)) await removeScrap(joinNative(folder, e.name));
}

const PREVIEW_DIR = ".tomada-preview";
const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * The folder in the workspace for preview pictures drawn by `engine`, made if needed: the engine writes only inside
 * the root. Stretches are named by what they show, so what an earlier run drew is used again, for a week. Another
 * engine may draw differently: its folder goes.
 */
export async function previewFolder(root: string, engine: string): Promise<PreviewFolder> {
  const all = joinNative(stripVerbatimPrefix(root), PREVIEW_DIR);
  const name = safeFileName(engine);
  const mine = joinNative(all, name);
  await mkdir(mine, { recursive: true });
  for (const e of await readDir(all).catch(() => [])) if (e.isDirectory && e.name !== name) await removeScrap(joinNative(all, e.name)).catch(() => {});
  const files: PreviewFile[] = [];
  for (const e of await readDir(mine)) {
    const path = joinNative(mine, e.name);
    const info = await stat(path).catch(() => null);
    const made = info?.mtime?.getTime() ?? 0;
    // Paused frames are one run's own: another window may still show today's.
    const kept = e.name.startsWith("part-") ? 7 * DAY_MS : DAY_MS;
    if (Date.now() - made > kept) await removeScrap(path).catch(() => {});
    else files.push({ name: e.name, bytes: info?.size ?? 0, at: made });
  }
  return {
    folder: toEngineRelative(`${PREVIEW_DIR}/${name}`),
    files,
    remove: (file) => removeScrap(joinNative(mine, file)),
    bytes: async (file) => (await stat(joinNative(mine, file))).size,
    free: () => invoke<number | null>("free_space_at", { path: mine }),
  };
}

/** A file's size on disk, false when it isn't there. A path the host may not look at is true: never a false "missing". */
export function fileOnDisk(absPath: string): Promise<number | boolean> {
  // A project asks about each of its files at once, a thousand for a long film: they go to the host as one question.
  asking ??= Promise.resolve().then(async () => {
    const paths = askedPaths.splice(0);
    asking = null;
    return invoke<(number | boolean)[]>("files_on_disk", { paths }).catch(() => paths.map(() => true));
  });
  const at = askedPaths.push(stripVerbatimPrefix(absPath)) - 1;
  return asking.then((there) => there[at] ?? true);
}
let asking: Promise<(number | boolean)[]> | null = null;
const askedPaths: string[] = [];

/**
 * What the user said about media `project` lists outside its folder, one answer per path. The native side opens the
 * allowed files to the viewer, looks at no others, and knows what the project lists by itself (src-tauri/src/outside.rs).
 */
export const outsideMedia = (project: string, paths: string[]): Promise<OutsideMedia[]> => ask("outside_media", { project, paths });
export const answerOutsideMedia = (project: string, paths: string[], allow: boolean): Promise<string | null> => ask("answer_outside_media", { project, paths, allow });

/** Delete one of the app's own files: a preview picture or its folder, or a render's leftover. Any other is refused (src-tauri/src/scraps.rs). */
const removeScrap = (path: string): Promise<void> => ask("remove_scrap", { path });

const CHUNK = 4 * 1024 * 1024;

/**
 * Byte-for-byte equality, cheapest check first: sizes, then a streamed compare
 * that stops at the first difference. For identical files this reads both
 * once, which is never more work than the copy it saves.
 */
export async function sameContent(a: string, b: string): Promise<boolean> {
  const [sa, sb] = await Promise.all([stat(a), stat(b)]);
  if (!sa.isFile || !sb.isFile || sa.size !== sb.size) return false;
  const [fa, fb] = await Promise.all([openFile(a, { read: true }), openFile(b, { read: true })]);
  try {
    const ba = new Uint8Array(CHUNK);
    const bb = new Uint8Array(CHUNK);
    for (;;) {
      const [na, nb] = await Promise.all([readFully(fa, ba), readFully(fb, bb)]);
      if (na !== nb) return false;
      if (na === 0) return true;
      for (let i = 0; i < na; i++) if (ba[i] !== bb[i]) return false;
    }
  } finally {
    await Promise.all([fa.close(), fb.close()]).catch(() => {});
  }
}

/** Fill `buf` unless the file ends first; returns the byte count. */
async function readFully(file: FileHandle, buf: Uint8Array): Promise<number> {
  let filled = 0;
  while (filled < buf.length) {
    const view = buf.subarray(filled);
    const n = await file.read(view);
    if (n === null || n === 0) break;
    filled += n;
  }
  return filled;
}

/** Native absolute path for an engine-relative one. */
export function resolveInWorkspace(root: string, rel: string): string {
  return joinNative(stripVerbatimPrefix(root), toEngineRelative(rel));
}

/** A URL the `<video>`/`<audio>` element can play, through the asset protocol. */
export function fileUrl(absPath: string): string {
  return convertFileSrc(stripVerbatimPrefix(absPath));
}

export function lastWorkspace(): string | null {
  try {
    return globalThis.localStorage?.getItem(LAST_WORKSPACE_KEY) ?? null;
  } catch {
    return null;
  }
}

export function rememberWorkspace(root: string): void {
  try {
    globalThis.localStorage?.setItem(LAST_WORKSPACE_KEY, root);
  } catch {
    // Storage can be unavailable; the user just picks again next time.
  }
}

/**
 * The session record agents' engines read (src-tauri/src/session.rs): the workspace folder(s), and the project
 * shown with its revision. Rust owns the files and the heartbeat; a failure only costs agents the hint, so it's logged.
 */
function reportSession(command: "session_roots" | "session_projects", args: Record<string, unknown>): Promise<void> {
  if (!isTauri()) return Promise.resolve();
  // One at a time: two sent together can arrive the other way round, and the record would keep the older one.
  reports = reports.then(() => invoke<void>(command, args)).catch((e: unknown) => console.warn(`Tomada: couldn't update the session record (${String(e)}).`));
  return reports;
}
let reports: Promise<void> = Promise.resolve();
const reportRoots = (roots: string[]) => reportSession("session_roots", { roots });
const reportProjects = (projects: { path: string; branch: string; revision: number }[]) => reportSession("session_projects", { projects });

/** Before the window closes: `save` gets a few seconds (src-tauri lib.rs, CLOSING), then the engine stops. */
export async function onClosing(save: () => Promise<void>): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen("tomada://closing", () => void save().finally(() => invoke("ready_to_close").catch(() => {})));
}

/** The typed surface, for code that wants to take the host as a dependency. */
export interface Host {
  isTauri(): boolean;
  defaultWorkspace(): Promise<string>;
  homeFolder(): Promise<string>;
  ensureWorkspace(root: string): Promise<void>;
  pickWorkspace(): Promise<string | null>;
  pickMedia(): Promise<string[]>;
  pickProject(): Promise<string | null>;
  pickProjects(): Promise<string[]>;
  lookAtProject(path: string, ticked: boolean): Promise<boolean>;
  allowFootage(project: string, files: string[]): Promise<void>;
  projectsDone(projects?: string[]): Promise<void>;
  openChosenProject(path: string): Promise<string>;
  lookAtChosenProject(path: string): Promise<string>;
  projectFiles(paths: string[]): Promise<(number | null)[]>;
  recentProjects(): Promise<{ path: string; opened: number; present: boolean }[]>;
  forgetProject(path: string): Promise<void>;
  restoreProject(path: string): Promise<void>;
  projectRooted(path: string): Promise<boolean | null>;
  rootProject(path: string, own: boolean, made?: boolean): Promise<void>;
  newProjectsFolder(): Promise<string | null>;
  pickNewProjectsFolder(): Promise<string | null>;
  resetNewProjectsFolder(): Promise<void>;
  pickProjectFolder(): Promise<string | null>;
  useForNewProjects(folder: string): Promise<void>;
  folderProblem(folder: string, name: string): Promise<FolderProblem | null>;
  showWorkspace(): Promise<void>;
  reviewLook: typeof reviewLook;
  reviewWrite: typeof reviewWrite;
  reviewPicture: typeof reviewPicture;
  revealPath(path: string): Promise<void>;
  playVideo(path: string): Promise<void>;
  listProjects(root: string): Promise<string[]>;
  ensureInWorkspace(root: string, absPath: string): Promise<string>;
  prepareExport(root: string, dir: string, fileName: string): Promise<string>;
  removeExportScraps(root: string, rel: string): Promise<void>;
  previewFolder(root: string, engine: string): Promise<PreviewFolder>;
  fileOnDisk(absPath: string): Promise<number | boolean>;
  outsideMedia(project: string, paths: string[]): Promise<OutsideMedia[]>;
  answerOutsideMedia(project: string, paths: string[], allow: boolean): Promise<string | null>;
  resolveInWorkspace(root: string, rel: string): string;
  fileUrl(absPath: string): string;
  lastWorkspace(): string | null;
  rememberWorkspace(root: string): void;
  reportRoots(roots: string[]): Promise<void>;
  reportProjects(projects: { path: string; branch: string; revision: number }[]): Promise<void>;
}

export const host: Host = {
  isTauri,
  defaultWorkspace,
  homeFolder,
  ensureWorkspace,
  pickWorkspace,
  pickMedia,
  pickProject,
  pickProjects,
  lookAtProject,
  allowFootage,
  projectsDone,
  openChosenProject,
  lookAtChosenProject,
  projectFiles,
  recentProjects,
  forgetProject,
  restoreProject,
  projectRooted,
  rootProject,
  newProjectsFolder,
  pickNewProjectsFolder,
  resetNewProjectsFolder,
  pickProjectFolder,
  useForNewProjects,
  folderProblem,
  showWorkspace,
  reviewLook,
  reviewWrite,
  reviewPicture,
  revealPath,
  playVideo,
  listProjects,
  ensureInWorkspace,
  prepareExport,
  removeExportScraps,
  previewFolder,
  fileOnDisk,
  outsideMedia,
  answerOutsideMedia,
  resolveInWorkspace,
  fileUrl,
  lastWorkspace,
  rememberWorkspace,
  reportRoots,
  reportProjects,
};
