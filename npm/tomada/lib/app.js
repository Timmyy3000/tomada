import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, constants, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { words } from "./main.js";
import { ask, byHand, download, HERE, intel, megabytes, remove, SYSTEM } from "./system.js";

function run(program, args) {
  const said = spawnSync(program, args, { encoding: "utf8", windowsHide: true });
  if (said.error || said.status !== 0) throw new Error(`${program} ${args[0]} failed: ${said.error?.message ?? said.stderr.trim()}`);
  return said.stdout;
}

/** Codes a start gives while another program — a virus scanner looking at the fresh download, most often — holds the file. */
const HELD = new Set(["EBUSY", "EACCES", "EPERM"]);
/** How long, in all, a held file is waited out before Tomada gives up on starting it. */
const SOME_SECONDS = 10_000;

/** Wait `ms`, synchronously. The install runs in step, and nothing else is going on meanwhile. */
const nap = (ms) => void Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/** Whether `file` can be read now and is still the one that was checked. `false`: it can't be read yet, so it is still
 * held — wait on. Throws if it can be read but has changed: that file is never started. */
function free(file, sha256) {
  let bytes;
  try {
    bytes = readFileSync(file);
  } catch {
    return false;
  }
  const got = createHash("sha256").update(bytes).digest("hex");
  if (got !== sha256) throw new Error(`${file} was changed by another program while it was held open, so it wasn't started: its SHA-256 is now ${got}, not ${sha256}. Nothing of the changed file was used.`);
  return true;
}

/** The error when a held file is never freed. `held` marks it so the caller keeps the file for starting by hand. */
function heldError(file) {
  const e = new Error(`Tomada couldn't start ${file}: another program is holding it open — a virus scanner looking at the fresh download, say — or Windows or a rule here won't let it start. It lies at ${file}: wait a moment and run "npx tomada@latest app" again, or start that file yourself.`);
  e.held = true;
  return e;
}

/**
 * Start the downloaded installer. A program that holds the fresh file open — most often a virus scanner looking at it —
 * makes the start fail for a moment; that, and only that, is waited out for [`SOME_SECONDS`]. The file that is started
 * must still be the one that was checked, so after each wait the file is looked at, and it is started again only once a
 * look has succeeded and found it unchanged; a file that can't be read counts as still held. `spawn` and `sleep` are
 * passed only by the test.
 */
export function startInstaller(file, args, sha256, spawn = spawnSync, sleep = nap) {
  const held = (e) => !!e && HELD.has(e.code);
  let waited = 0;
  let pause = 200;
  for (;;) {
    const said = spawn(file, args, { encoding: "utf8", windowsHide: true });
    if (!said.error && said.status === 0) return said.stdout;
    if (!held(said.error)) {
      if (said.error) throw new Error(`${file} ${args[0] ?? ""} couldn't start: ${said.error.message}`);
      throw new Error(`${file} ${args[0] ?? ""} ended with an error (${said.status}): ${(said.stderr ?? "").trim()}`);
    }
    // Held by another program. Wait, then look; start again only once a look has succeeded and the file is unchanged.
    do {
      if (waited + pause > SOME_SECONDS) throw heldError(file);
      sleep(pause);
      waited += pause;
      pause = Math.min(pause * 2, 2000);
    } while (!free(file, sha256));
  }
}

/**
 * Run `use(work)` with a fresh temporary folder. It is removed afterwards — unless the work stopped because a held
 * installer was never freed (`e.held`), when the folder is kept so the file it names can be started by hand. A
 * clean-up that itself fails (the held file can't be removed either) never hides the first error. `clean` is passed
 * only by the test.
 */
export async function inWork(use, clean = remove) {
  const work = mkdtempSync(join(tmpdir(), "tomada-app-"));
  let keep = false;
  try {
    return await use(work);
  } catch (e) {
    keep = e?.held === true;
    throw e;
  } finally {
    if (!keep) {
      try {
        clean(work);
      } catch {
        // Leave it to the OS to clear its temporary folder: a failed clean-up must not replace the real error.
      }
    }
  }
}

const SYSTEMS = {
  "win32-x64": {
    running: () => run(join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tasklist.exe"), ["/FI", "IMAGENAME eq tomada-desktop.exe", "/NH", "/FO", "CSV"]).includes("tomada-desktop.exe"),
    where: () => join(process.env.LOCALAPPDATA ?? "", "Tomada"),
    about: "It isn't signed yet. Where Smart App Control is on, Windows blocks it, and there is no way round that but turning Smart App Control off.",
    install(file, where, sha256) {
      // For this user only, without questions: they were asked here. A scanner on the fresh file is waited out.
      startInstaller(file, ["/S"], sha256);
      const app = join(where, "tomada-desktop.exe");
      if (!existsSync(app)) throw new Error(`the installer ended, but ${app} isn't there`);
      return () => spawn(app, [], { detached: true, stdio: "ignore" }).unref();
    },
  },
  "darwin-arm64": {
    running: () => spawnSync("/usr/bin/pgrep", ["-x", "tomada-desktop"]).status === 0,
    where() {
      try {
        accessSync("/Applications", constants.W_OK);
        return "/Applications/Tomada.app";
      } catch {
        return join(homedir(), "Applications", "Tomada.app");
      }
    },
    about: `Apple hasn't checked it: it isn't notarised yet. macOS asks about such apps when a browser downloaded them, and
             doesn't when this command did. What was checked instead is that it's the very file this package names.`,
    install(file, where) {
      const work = mkdtempSync(join(tmpdir(), "tomada-"));
      const disk = join(work, "disk");
      mkdirSync(disk);
      run("/usr/bin/hdiutil", ["attach", file, "-nobrowse", "-readonly", "-noautoopen", "-mountpoint", disk]);
      const fresh = `${where}.new`;
      try {
        mkdirSync(join(where, ".."), { recursive: true });
        remove(fresh);
        run("/usr/bin/ditto", [join(disk, "Tomada.app"), fresh]);
        run("/usr/bin/codesign", ["--verify", "--deep", "--strict", fresh]);
        // The old one goes only when the new one is whole.
        if (existsSync(where)) renameSync(where, join(work, "old.app"));
        renameSync(fresh, where);
      } finally {
        remove(fresh);
        spawnSync("/usr/bin/hdiutil", ["detach", disk, "-force"]);
        remove(work);
      }
      return () => run("/usr/bin/open", [where]);
    },
  },
};

export async function app(args) {
  const { yes, "dry-run": dry } = words(args, { flags: ["yes", "dry-run"] });
  // Written into the package when it is made, with the hash: the release can't change afterwards without being noticed.
  const release = JSON.parse(readFileSync(join(HERE, "release.json"), "utf8"));
  const file = release.files[SYSTEM];
  const system = SYSTEMS[SYSTEM];
  if (!file || !system) {
    if (SYSTEM === "darwin-x64") throw new Error(intel());
    if (release.byHand?.includes(SYSTEM) && process.platform === "darwin") {
      console.log(`This command doesn't install Tomada on a Mac yet. Nothing was downloaded.
There is an early test version of the desktop app for Macs with Apple silicon, which you install yourself:
  Download     https://github.com/Timmyy3000/tomada/releases/tag/v${release.version}
  How to       https://github.com/Timmyy3000/tomada/blob/main/docs/mac.md
Your agent can use Tomada without the app. To connect it, ${byHand("setup")}`);
      return 1;
    }
    const here = process.platform === "darwin" ? "the Mac" : process.platform === "linux" ? "Linux" : SYSTEM;
    const names = { "win32-x64": "Windows 10 and 11 (64-bit)", "darwin-arm64": "Macs with Apple silicon" };
    const known = [...Object.keys(release.files), ...(release.byHand ?? [])].map((s) => names[s] ?? s).join(" and ");
    console.log(`Tomada ${release.version} has no app for ${here}${known ? `, only for ${known}` : ""}. Nothing was downloaded.`);
    if (process.platform === "linux") console.log(`The engine works here without it. To connect an agent to it, ${byHand("setup")}`);
    return 1;
  }
  const where = system.where();
  console.log(`Tomada ${release.version}, the desktop app${existsSync(where) ? " (replaces the one that is there; your projects stay)" : ""}
  Download   ${file.name}, ${megabytes(file.bytes)}
  From       ${file.url}
  Checked    SHA-256 ${file.sha256}
  Goes to    ${where}
  Know this  ${system.about}`);
  if (dry) return 0;
  if (!(await ask("Install it?", yes))) return 1;
  if (system.running()) throw new Error("Tomada is open. Close it, then run this again");
  return inWork(async (work) => {
    const to = join(work, file.name);
    await download(file.url, to, file);
    const open = system.install(to, where, file.sha256);
    open();
    console.log("Tomada is installed and opens now. To update it later, run this in a folder of your own: npx tomada@latest app");
    return 0;
  });
}
