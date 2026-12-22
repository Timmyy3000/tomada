/**
 * Workspace path handling without Node: the engine confines every path to its
 * root and takes paths relative to it. These helpers only decide what to send
 * and what to show; the engine still checks every path (unsafe_path).
 */

/** Drop the Windows verbatim prefix (\\?\C:\x, \\?\UNC\host\share) before a path reaches the UI. */
export function stripVerbatim(p: string): string {
  if (/^\\\\\?\\UNC\\/i.test(p)) return `\\\\${p.slice(8)}`;
  // Only before a drive: what else can follow (GLOBALROOT, Volume{…}) is no path without it.
  if (/^\\\\\?\\[A-Za-z]:/.test(p)) return p.slice(4);
  return p;
}

const DRIVE = /^[A-Za-z]:/;

export function isAbsolute(p: string): boolean {
  const s = stripVerbatim(p);
  return s.startsWith("/") || s.startsWith("\\") || DRIVE.test(s);
}

/** Forward slashes, no empty or "." segments, ".." resolved where possible. */
export function normalize(p: string): string {
  const s = stripVerbatim(p).replace(/\\/g, "/");
  const lead = s.startsWith("//") ? "//" : s.startsWith("/") ? "/" : "";
  const out: string[] = [];
  for (const part of s.slice(lead.length).split("/")) {
    if (part === "" || part === ".") continue;
    if (part === ".." && out.length > 0 && out[out.length - 1] !== ".." && !(out.length === 1 && DRIVE.test(out[0]!) && out[0]!.length === 2)) out.pop();
    else out.push(part);
  }
  return lead + out.join("/");
}

/**
 * `abs` relative to `root` with forward slashes, or null when it isn't inside
 * the root. Drive-letter roots compare case-insensitively.
 */
export function relativeTo(root: string, abs: string): string | null {
  const r = normalize(root).replace(/\/+$/, "");
  const a = normalize(abs);
  const fold = DRIVE.test(r) ? (x: string) => x.toLowerCase() : (x: string) => x;
  if (fold(a) === fold(r)) return "";
  if (!fold(a).startsWith(`${fold(r)}/`)) return null;
  const rel = a.slice(r.length + 1);
  return rel.split("/").includes("..") ? null : rel;
}

/**
 * Where a media file is, from MediaInfo.path: relative to the first root, or (0.15) the whole resolved path
 * for media outside it, on Windows in the \\?\ form, which is used as it is without the prefix.
 */
export function mediaPath(root: string, p: string): string {
  if (isAbsolute(p)) return stripVerbatim(p);
  // One that climbs out is named by where it leads, as the native side works it out too.
  if (!/(^|[\\/])\.\.([\\/]|$)/.test(p)) return joinRoot(root, p);
  const abs = normalize(joinRoot(root, p));
  return root.includes("\\") ? abs.replace(/\//g, "\\") : abs;
}

/**
 * Whether MediaInfo.path is to be taken for a file outside `root`: anything but a plain relative path that stays in it,
 * or a plain path under it from the same drive (or, elsewhere than on Windows, from /). Windows has many more ways to
 * write a path, some of which reach another computer, so none of those is worked out here: the native side is asked
 * (src-tauri/src/outside.rs), and what it doesn't know is not opened.
 */
export function outsideWorkspace(root: string, p: string): boolean {
  const drive = /^(?:\\\\\?\\)?([A-Za-z]:[\\/].*)$/.exec(p)?.[1];
  const posix = root.startsWith("/") && !root.startsWith("//") && /^\/(?![\\/])/.test(p) ? p : undefined;
  const relative = /^[\\/]/.test(p) || /^[A-Za-z]:/.test(p) ? undefined : p;
  const path = drive ?? posix ?? relative;
  if (path === undefined) return true;
  // A colon names a stream, or a drive again; Windows reads "..." and ".. " as it likes.
  const parts = path.slice(drive ? 3 : 0).split(/[\\/]/);
  if (!posix && parts.some((s) => s.includes(":") || (/^[. ]+$/.test(s) && s !== "." && s !== ".."))) return true;
  return relativeTo(root, relative === undefined ? path : `${normalize(root)}/${relative}`) === null;
}

/** A path relative to the root, made absolute for display, in the root's own style. */
export function joinRoot(root: string, rel: string): string {
  const r = stripVerbatim(root).replace(/[\\/]+$/, "");
  const sep = r.includes("\\") && !r.includes("/") ? "\\" : "/";
  return rel ? `${r}${sep}${rel.split("/").join(sep)}` : r;
}

export function basename(p: string): string {
  const s = normalize(p);
  return s.slice(s.lastIndexOf("/") + 1);
}

export function dirname(rel: string): string {
  const i = rel.lastIndexOf("/");
  return i < 0 ? "" : rel.slice(0, i);
}

/** Whether `entry` is a scratch file the engine renders `name` into before renaming it: .<name>.<pid>-<n>[.side].tmp. */
export function isRenderScrap(entry: string, name: string): boolean {
  return entry.startsWith(`.${name}.`) && /^\d+-\d+(\.side)?\.tmp$/.test(entry.slice(name.length + 2));
}
