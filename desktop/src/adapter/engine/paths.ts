/**
 * Workspace path handling without Node: the engine confines every path to its
 * root and takes paths relative to it. These helpers only decide what to send
 * and what to show; the engine still checks every path (unsafe_path).
 */

/** Drop the Windows verbatim prefix (\\?\C:\x, \\?\UNC\host\share) before a path reaches the UI. */
export function stripVerbatim(p: string): string {
  if (p.startsWith("\\\\?\\UNC\\")) return `\\\\${p.slice(8)}`;
  if (p.startsWith("\\\\?\\")) return p.slice(4);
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
  return isAbsolute(p) ? stripVerbatim(p) : joinRoot(root, p);
}

/**
 * Whether MediaInfo.path is a file outside `root`: only an absolute path (0.15) can be, and only when it isn't under
 * the root. Preview and export in this app read the root alone, so this is the one test for both.
 */
export function outsideWorkspace(root: string, p: string): boolean {
  return isAbsolute(p) && relativeTo(root, stripVerbatim(p)) === null;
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
