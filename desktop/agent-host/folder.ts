import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import type { FolderSettings } from "./events";

/*
 * What a project's folder, or one above it, brings for the agent: settings, servers, hooks, skills and words. A folder
 * can come from somebody else, and Claude Code's and Codex's own windows ask before they use such things. Run by a
 * program they don't ask: Claude Code uses them, and Codex even writes the folder down as trusted (seen in 0.180, as soon
 * as it may write). So Tomada asks, once, and tells both what the answer was.
 */

/** Whole folders of settings: anything in them can start a program, a skill or an agent's description too. */
const FOLDERS = [".claude", ".codex", ".agents"];
const SERVERS = ".mcp.json";
const WORDS = ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "AGENTS.override.md"];
/** In the folders above, but only words, or left there by the programs themselves. */
const QUIET = /^\.claude\/(CLAUDE\.md$|rules\/|worktrees\/|.*\.lock$)/;
/** More than anybody writes by hand: from there on the names and sizes count. */
const MANY = 2000;
const LARGE = 1024 * 1024;

function* within(dir: string): Generator<string> {
  for (const e of readdirSync(dir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* within(p);
    else yield p;
  }
}

/** Null when neither the folder nor one above it brings anything. The person's own folder, and what is above it, is theirs. */
export function folderSettings(cwd: string, home = homedir()): FolderSettings | null {
  const files: string[] = [];
  const hash = createHash("sha256");
  let starts = 0;
  const same = (a: string, b: string) => (process.platform === "win32" ? a.toLowerCase() === b.toLowerCase() : a === b);
  const real = (dir: string) => {
    try {
      return realpathSync(dir);
    } catch {
      return resolve(dir);
    }
  };
  const [from, own] = [real(cwd), real(home)];
  const seen = (file: string) => relative(from, file).replace(/\\/g, "/");
  const there = (file: string) => {
    try {
      return lstatSync(file);
    } catch {
      return null;
    }
  };
  const count = (file: string) => {
    starts++;
    const size = there(file)?.size ?? -1;
    hash.update(`${seen(file)}\0${size}\0`);
    // A link counts as what it leads to. One that can't be read counts by its name.
    try {
      if (starts <= MANY && size <= LARGE) hash.update(readFileSync(file));
    } catch {
      hash.update("?");
    }
  };
  for (let dir = from; !same(dir, own); dir = dirname(dir)) {
    for (const name of FOLDERS) {
      const folder = join(dir, name);
      const is = there(folder);
      if (!is) continue;
      const before = starts;
      try {
        for (const file of within(folder)) if (!QUIET.test(relative(dir, file).replace(/\\/g, "/"))) count(file);
      } catch {
        // A link, or a folder that can't be looked into: there is something, and nobody knows what.
        count(folder);
      }
      if (starts > before || is.isDirectory()) files.push(`${seen(folder)}/`);
    }
    if (there(join(dir, SERVERS))) {
      count(join(dir, SERVERS));
      files.push(seen(join(dir, SERVERS)));
    }
    for (const name of WORDS) if (there(join(dir, name))) files.push(seen(join(dir, name)));
    if (dirname(dir) === dir) break;
  }
  return files.length ? { mark: starts ? hash.digest("hex").slice(0, 32) : "words", files, starts: starts > 0 } : null;
}
