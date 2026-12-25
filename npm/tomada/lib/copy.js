import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, statSync } from "node:fs";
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

/** Start an engine as an agent does: it says what it is, and ends with its input. Throws where it doesn't. */
function starts(program) {
  const hello = { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "setup", version: VERSION } } };
  const said = spawnSync(program, ["--root", home(), "--no-app", "--no-cache"], { cwd: home(), input: `${JSON.stringify(hello)}\n`, encoding: "utf8", timeout: 60000, windowsHide: true });
  if (said.status !== 0 || !said.stdout.includes('"serverInfo"')) throw new Error(`the engine doesn't start here: ${said.error?.message ?? (said.stderr.trim() || `it ended with ${said.status ?? said.signal}`)}`);
}

/** Rename a folder. Windows refuses while something, such as a virus scanner, looks at a file in it: a moment later it doesn't. */
function move(from, to) {
  for (let tries = 0; ; tries++) {
    try {
      return renameSync(from, to);
    } catch (e) {
      if (tries === 20 || !["EPERM", "EACCES", "EBUSY"].includes(e.code)) throw e;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200);
    }
  }
}

/** Copy the engine npm brought to its place, whole or not at all, unless the very same is there. It starts, or this throws. */
export function copy() {
  const [from, to] = [engine(), place()];
  if (existsSync(to) && same(from, to)) {
    chmodSync(to, 0o755);
    return starts(to);
  }
  mkdirSync(home(), { recursive: true });
  const work = mkdtempSync(join(home(), "copying-"));
  // One of this version that is damaged. It goes only when the new one is there.
  const old = `${work}-old`;
  try {
    copyFileSync(from, join(work, NAME));
    chmodSync(join(work, NAME), 0o755);
    // File by file: Node's cpSync fails on Windows for names outside ASCII (nodejs/node#61878), such as a person's.
    const beside = dirname(from);
    if (existsSync(join(beside, "LICENSE"))) copyFileSync(join(beside, "LICENSE"), join(work, "LICENSE"));
    if (existsSync(join(beside, "licenses"))) {
      mkdirSync(join(work, "licenses"));
      for (const name of readdirSync(join(beside, "licenses"))) copyFileSync(join(beside, "licenses", name), join(work, "licenses", name));
    }
    if (!same(from, join(work, NAME))) throw new Error("the copy of the engine isn't like the engine. Is the disk full?");
    starts(join(work, NAME));
    const replaces = existsSync(dirname(to));
    try {
      if (replaces) move(dirname(to), old);
      try {
        move(work, dirname(to));
      } catch (e) {
        if (replaces) move(old, dirname(to));
        throw e;
      }
    } catch (e) {
      throw new Error(`the engine can't be put at ${dirname(to)}: ${e.message}.${replaces ? " If an agent is open, close it, then run this again" : " Run this again"}`);
    }
  } finally {
    for (const dir of [work, old]) {
      try {
        rmSync(dir, { recursive: true, force: true });
      } catch {
        // The next setup or undo removes it.
      }
    }
  }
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
  // By where they really are: the same folder can be spelled through a link, or in other letters.
  const real = (dir) => {
    try {
      return realpathSync.native(dir);
    } catch {
      return dir;
    }
  };
  const kept = used.filter(Boolean).map((program) => real(dirname(program)));
  return readdirSync(home())
    .filter((name) => /^(engine|copying)-/.test(name))
    .map((name) => join(home(), name))
    .filter((dir) => {
      if (kept.includes(real(dir))) return false;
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
