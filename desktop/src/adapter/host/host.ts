import { convertFileSrc, isTauri as tauriRuntime } from "@tauri-apps/api/core";
import { documentDir } from "@tauri-apps/api/path";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { copyFile, exists, mkdir, open as openFile, readDir, stat, type FileHandle } from "@tauri-apps/plugin-fs";
import { baseName, joinNative, relativeToRoot, safeFileName, stripVerbatimPrefix, toEngineRelative, uniqueName } from "./paths";

/**
 * The desktop host: native dialogs, workspace files and playable URLs. Only
 * this module and the transport touch `@tauri-apps/*`; the UI reaches the
 * engine through `TomadaClient`.
 *
 * The workspace is a folder the tester owns (default `Documents/Tomada Test`).
 * It must live outside any checkout or build folder, and nothing here deletes
 * from it: media is copied in, never moved or overwritten.
 */

export const MEDIA_DIR = "media";
export const DEFAULT_WORKSPACE_NAME = "Tomada Test";
export const MEDIA_EXTENSIONS = ["mp4", "mov", "mkv", "webm", "wav", "m4a"] as const;
const LAST_WORKSPACE_KEY = "tomada.host.lastWorkspace";

export function isTauri(): boolean {
  try {
    return tauriRuntime();
  } catch {
    return false;
  }
}

/** `Documents/Tomada Test` for this user. Statically in fs and asset scope, so it works without a dialog. */
export async function defaultWorkspace(): Promise<string> {
  return joinNative(await documentDir(), DEFAULT_WORKSPACE_NAME);
}

/** Create the workspace and its media folder if they're missing. Never removes anything. */
export async function ensureWorkspace(root: string): Promise<void> {
  await mkdir(joinNative(stripVerbatimPrefix(root), MEDIA_DIR), { recursive: true });
}

/**
 * Ask for a workspace folder. Picking it through the dialog adds it (recursively)
 * to the fs and asset-protocol scopes; the persisted-scope plugin keeps that
 * across restarts. Remembers the choice.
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

/** Ask for media files. Picking a file adds it to the fs scope so it can be copied in. */
export async function pickMedia(): Promise<string[]> {
  const picked = await openDialog({
    multiple: true,
    directory: false,
    title: "Choose media",
    filters: [{ name: "Video and audio", extensions: [...MEDIA_EXTENSIONS] }],
  });
  if (picked === null) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** `*.toma` files at the top of the workspace, as engine-relative paths, sorted. */
export async function listProjects(root: string): Promise<string[]> {
  const entries = await readDir(stripVerbatimPrefix(root));
  return entries
    .filter((e) => e.isFile && /\.toma$/i.test(e.name))
    .map((e) => toEngineRelative(e.name))
    .sort((a, b) => a.localeCompare(b));
}

/** Serialises name choice only; copies run outside it, in parallel. */
let nameLock: Promise<unknown> = Promise.resolve();
/** Copies in flight, by lower-cased destination: who is writing it and when it's done. */
const copying = new Map<string, { src: string; done: Promise<boolean> }>();
const fileKey = (p: string) => p.replace(/\\/g, "/").toLowerCase();

/**
 * Engine-relative path (forward slashes) for a file the user picked. A file
 * already inside the workspace is used where it is. One outside is copied into
 * `media/`: an existing file with the same name and identical bytes is reused,
 * otherwise the first free name ("clip-1.mp4", ...) is taken. Nothing is
 * overwritten.
 *
 * Choosing the name runs one call at a time, so two imports can't pick the
 * same one; a name being written by another import counts as taken (or, for
 * the same source file, is reused once that copy ends). The copies themselves
 * run in parallel.
 */
export async function ensureInWorkspace(root: string, absPath: string): Promise<string> {
  const r = stripVerbatimPrefix(root);
  const src = stripVerbatimPrefix(absPath);
  const inside = relativeToRoot(r, src);
  if (inside !== null) return toEngineRelative(inside);

  const chosen = nameLock.then(() => chooseName(r, src));
  nameLock = chosen.catch(() => {});
  const { name, dest, wait, release } = await chosen;
  if (wait && !(await wait)) throw new Error(`Copying ${baseName(src)} into the workspace failed.`);
  if (release) {
    let ok = false;
    try {
      await copyFile(src, dest);
      ok = true;
    } finally {
      release(ok);
    }
  }
  return toEngineRelative(`${MEDIA_DIR}/${name}`);
}

async function chooseName(root: string, src: string) {
  const mediaDir = joinNative(root, MEDIA_DIR);
  await mkdir(mediaDir, { recursive: true });

  let reuse = false;
  let wait: Promise<boolean> | undefined;
  const name = await uniqueName(safeFileName(baseName(src)), async (candidate) => {
    const dest = joinNative(mediaDir, candidate);
    const busy = copying.get(fileKey(dest));
    if (busy) {
      if (fileKey(busy.src) !== fileKey(src)) return true;
      reuse = true;
      wait = busy.done;
      return false;
    }
    if (!(await exists(dest))) return false;
    if (await sameContent(src, dest)) {
      reuse = true;
      return false;
    }
    return true;
  });
  const dest = joinNative(mediaDir, name);
  if (reuse) return { name, dest, wait };
  // Reserve the name before the lock is released.
  let finish!: (ok: boolean) => void;
  const done = new Promise<boolean>((res) => (finish = res));
  const key = fileKey(dest);
  copying.set(key, { src, done });
  const release = (ok: boolean) => {
    copying.delete(key);
    finish(ok);
  };
  return { name, dest, release };
}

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

/** The typed surface, for code that wants to take the host as a dependency. */
export interface Host {
  isTauri(): boolean;
  defaultWorkspace(): Promise<string>;
  ensureWorkspace(root: string): Promise<void>;
  pickWorkspace(): Promise<string | null>;
  pickMedia(): Promise<string[]>;
  listProjects(root: string): Promise<string[]>;
  ensureInWorkspace(root: string, absPath: string): Promise<string>;
  resolveInWorkspace(root: string, rel: string): string;
  fileUrl(absPath: string): string;
  lastWorkspace(): string | null;
  rememberWorkspace(root: string): void;
}

export const host: Host = {
  isTauri,
  defaultWorkspace,
  ensureWorkspace,
  pickWorkspace,
  pickMedia,
  listProjects,
  ensureInWorkspace,
  resolveInWorkspace,
  fileUrl,
  lastWorkspace,
  rememberWorkspace,
};
