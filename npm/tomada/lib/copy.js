import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, statSync } from "node:fs";
import { dirname, join, sep } from "node:path";
import { engine, exe, home, VERSION } from "./system.js";

/*
 * The engine that agents start: a copy of its own, for each version. An agent starts its servers in the project's
 * folder, and npx, bunx and Node itself take settings and programs from there. So the agent's settings name this one
 * program by its whole path, and nothing comes between.
 */

const NAME = exe("tomada-mcp");
export const place = () => join(home(), `engine-${VERSION}`, NAME);
const same = (a, b) => statSync(a).size === statSync(b).size && readFileSync(a).equals(readFileSync(b));

/** Copy the engine npm brought to its place, whole or not at all, unless the very same is there. */
export function copy() {
  const [from, to] = [engine(), place()];
  if (existsSync(to) && same(from, to)) return;
  mkdirSync(home(), { recursive: true });
  const work = mkdtempSync(join(home(), "copying-"));
  try {
    copyFileSync(from, join(work, NAME));
    chmodSync(join(work, NAME), 0o755);
    for (const name of ["LICENSE", "licenses"]) if (existsSync(join(dirname(from), name))) cpSync(join(dirname(from), name), join(work, name), { recursive: true });
    if (!same(from, join(work, NAME))) throw new Error("the copy of the engine isn't like the engine. Is the disk full?");
    try {
      rmSync(dirname(to), { recursive: true, force: true });
      renameSync(work, dirname(to));
    } catch (e) {
      throw new Error(`${dirname(to)} can't be replaced: ${e.message}. Close your agents, then run this again`);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  // As an agent does. It says what it is, and ends with its input.
  const hello = { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "setup", version: VERSION } } };
  const said = spawnSync(to, ["--root", home(), "--no-app", "--no-cache"], { cwd: home(), input: `${JSON.stringify(hello)}\n`, encoding: "utf8", timeout: 60000, windowsHide: true });
  if (said.status !== 0 || !said.stdout.includes('"serverInfo"')) throw new Error(`the engine doesn't start here: ${said.error?.message ?? said.stderr.trim()}`);
}

/** Whether a program of this folder is running. Windows isn't asked: it doesn't let go of one that is. */
function runs(dir) {
  const inside = (file) => file.startsWith(realpathSync(dir) + sep);
  if (process.platform === "darwin") return spawnSync("/bin/ps", ["-Axo", "comm="], { encoding: "utf8", maxBuffer: 8 << 20 }).stdout.split("\n").some(inside);
  if (process.platform !== "linux") return false;
  return readdirSync("/proc").some((pid) => {
    try {
      return /^\d+$/.test(pid) && inside(readlinkSync(`/proc/${pid}/exe`));
    } catch {
      // Ended meanwhile, or somebody else's.
      return false;
    }
  });
}

/** Remove the copies that none of `used` is in, and what a broken-off one left. The folders that have to stay. */
export function clear(used) {
  if (!existsSync(home())) return [];
  const kept = used.filter(Boolean).map(dirname);
  return readdirSync(home())
    .filter((name) => /^(engine|copying)-/.test(name))
    .map((name) => join(home(), name))
    .filter((dir) => {
      if (kept.includes(dir)) return false;
      if (runs(dir)) return true;
      try {
        // The program first: where it can't be removed, nothing else of it goes.
        rmSync(join(dir, NAME), { force: true });
        rmSync(dir, { recursive: true, force: true });
        return false;
      } catch {
        return true;
      }
    });
}
