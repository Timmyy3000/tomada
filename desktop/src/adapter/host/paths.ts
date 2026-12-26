/**
 * Pure path helpers for the desktop host. They take native paths from the OS
 * (Windows or POSIX) and produce workspace-relative paths for the engine, which
 * always uses forward slashes and refuses anything outside its root.
 *
 * Absolute paths are normalised to forward slashes:
 *   C:\Users\me\a.mp4          -> C:/Users/me/a.mp4
 *   \\?\C:\Users\me\a.mp4      -> C:/Users/me/a.mp4
 *   \\server\share\a.mp4       -> //server/share/a.mp4
 *   \\?\UNC\server\share\a.mp4 -> //server/share/a.mp4
 *   /home/me/a.mp4             -> /home/me/a.mp4
 */

export class PathError extends Error {
  override readonly name = "PathError";
}

/** Prefix plus the remaining segments of an absolute path. */
interface Parsed {
  /** "C:/", "//server/share/" or "/". */
  prefix: string;
  segments: string[];
  windows: boolean;
}

const DRIVE = /^([A-Za-z]):(?:\/|$)/;

function parseAbsolute(input: string): Parsed {
  if (input.includes("\0")) throw new PathError("Path contains a NUL character.");
  let p = input.replace(/\\/g, "/");
  // Win32 verbatim and device prefixes.
  if (/^\/\/[?.]\/UNC\//i.test(p)) p = "//" + p.slice(8);
  else if (/^\/\/[?.]\/[A-Za-z]:/.test(p)) p = p.slice(4);

  const drive = DRIVE.exec(p);
  if (drive) {
    return { prefix: `${drive[1]!.toUpperCase()}:/`, segments: resolveSegments(p.slice(2), true), windows: true };
  }
  if (p.startsWith("//")) {
    const parts = p.slice(2).split("/").filter(Boolean);
    const [server, share, ...rest] = parts;
    if (!server || !share) throw new PathError(`Incomplete network path: ${input}`);
    return { prefix: `//${server}/${share}/`, segments: resolveSegments(rest.join("/"), true), windows: true };
  }
  if (p.startsWith("/")) return { prefix: "/", segments: resolveSegments(p, true), windows: false };
  throw new PathError(`Expected an absolute path: ${input}`);
}

/**
 * Resolve "." and ".." in a slash-separated path. When `clampAtRoot` is false,
 * a ".." that would climb above the start throws instead of being dropped.
 */
function resolveSegments(path: string, clampAtRoot: boolean): string[] {
  const out: string[] = [];
  for (const seg of path.split("/")) {
    if (seg === "" || seg === ".") continue;
    if (seg === "..") {
      if (out.length === 0) {
        if (clampAtRoot) throw new PathError("Path climbs above its root.");
        throw new PathError("Path escapes the workspace.");
      }
      out.pop();
      continue;
    }
    out.push(seg);
  }
  return out;
}

/**
 * Remove a Win32 verbatim prefix, keeping the native separators. The engine
 * returns results as `\\?\C:\...`; the webview, asset protocol and ffmpeg want
 * `C:\...` (and `\\?\UNC\server\share` becomes `\\server\share`).
 */
export function stripVerbatimPrefix(p: string): string {
  if (/^[\\/]{2}[?.][\\/]UNC[\\/]/i.test(p)) return "\\\\" + p.slice(8);
  if (/^[\\/]{2}[?.][\\/][A-Za-z]:/.test(p)) return p.slice(4);
  return p;
}

/** True for paths that look like Windows paths (drive letter or UNC/verbatim prefix). */
export function isWindowsPath(p: string): boolean {
  return /^[A-Za-z]:([\\/]|$)/.test(p) || /^[\\/]{2}/.test(p);
}

/** Normalise an absolute native path to forward slashes with "." and ".." resolved. */
export function normalizeAbsolute(p: string): string {
  const { prefix, segments } = parseAbsolute(p);
  return prefix + segments.join("/");
}

/**
 * The path of `absPath` relative to `root`, with forward slashes, or null when
 * it lies outside the root (or is the root itself). Windows comparisons ignore case.
 */
export function relativeToRoot(root: string, absPath: string): string | null {
  const r = parseAbsolute(root);
  const a = parseAbsolute(absPath);
  const fold = (s: string) => (r.windows || a.windows ? s.toLowerCase() : s);
  if (fold(r.prefix) !== fold(a.prefix)) return null;
  if (a.segments.length <= r.segments.length) return null;
  for (let i = 0; i < r.segments.length; i++) {
    if (fold(r.segments[i]!) !== fold(a.segments[i]!)) return null;
  }
  return a.segments.slice(r.segments.length).join("/");
}

/**
 * Validate and normalise a workspace-relative path for the engine: forward
 * slashes, no drive, no leading slash, no "..", no empty result.
 */
export function toEngineRelative(rel: string): string {
  if (rel.includes("\0")) throw new PathError("Path contains a NUL character.");
  const p = rel.replace(/\\/g, "/");
  if (p.startsWith("/") || /^[A-Za-z]:/.test(p)) throw new PathError(`Expected a relative path: ${rel}`);
  const segments = resolveSegments(p, false);
  if (segments.length === 0) throw new PathError("Path is empty.");
  return segments.join("/");
}

/** Join a native root with relative parts, keeping the root's separator style. */
export function joinNative(root: string, ...parts: string[]): string {
  const sep = root.includes("\\") && !root.includes("/") ? "\\" : "/";
  const trimmed = root.replace(/[\\/]+$/, "");
  const rest = parts.flatMap((part) => part.split(/[\\/]+/)).filter(Boolean);
  // A bare drive root ("C:\") or POSIX root ("/") trims to "C:" or "".
  return [trimmed, ...rest].join(sep) || sep;
}

/**
 * A folder as a person reads it, part by part: from their own folder on ("Documents", "Tomada"), else from the drive,
 * the computer in the network, or the Mac's disk. `home` is their own folder, null when it isn't known.
 */
export function readableFolder(path: string, home: string | null): string[] {
  const own = home === null ? null : relativeToRoot(home, path)?.split("/");
  // On a Mac, cloud folders lie deep in Library, under names that the Finder doesn't show.
  if (own?.[0] === "Library" && own[1] === "Mobile Documents" && own[2] === "com~apple~CloudDocs") return ["iCloud Drive", ...own.slice(3)];
  if (own?.[0] === "Library" && own[1] === "CloudStorage" && own.length > 3) return own.slice(2);
  // Right in their own folder: its name says where that is.
  if (own) return own.length > 1 ? own : [baseName(home!), ...own];
  const { prefix, segments, windows } = parseAbsolute(path);
  if (prefix.startsWith("//")) return [`\\\\${prefix.split("/")[2]!}`, prefix.split("/")[3]!, ...segments];
  if (windows) return [prefix.slice(0, 2), ...segments];
  return segments[0] === "Volumes" && segments.length > 1 ? segments.slice(1) : [`/${segments[0] ?? ""}`, ...segments.slice(1)];
}

/** Last segment of a native path. */
export function baseName(p: string): string {
  const parts = p.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? "";
}

/** Split "clip.final.mp4" into ["clip.final", ".mp4"]; dotfiles keep their name. */
export function splitExt(name: string): [string, string] {
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return [name, ""];
  return [name.slice(0, dot), name.slice(dot)];
}

/** Characters Windows refuses in file names, plus control characters. */
const UNSAFE = /[<>:"/\\|?*\u0000-\u001f]/g;

/** Make a file name safe on every desktop OS. */
export function safeFileName(name: string): string {
  const cleaned = name.replace(UNSAFE, "_").replace(/[. ]+$/, "");
  // Reserved device names on Windows, with any extension: the part before the first dot counts (CON.final.mp4).
  if (/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(cleaned)) return `_${cleaned}`;
  return cleaned || "file";
}

/**
 * First name in "a.mp4", "a-1.mp4", "a-2.mp4", ... that `isTaken` rejects.
 * Gives up after `limit` tries so a broken check can't loop forever.
 */
export async function uniqueName(name: string, isTaken: (candidate: string) => Promise<boolean>, limit = 1000): Promise<string> {
  const [stem, ext] = splitExt(name);
  for (let i = 0; i < limit; i++) {
    const candidate = i === 0 ? name : `${stem}-${i}${ext}`;
    if (!(await isTaken(candidate))) return candidate;
  }
  throw new PathError(`No free name for ${name} after ${limit} tries.`);
}
