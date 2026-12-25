import { spawn, spawnSync } from "node:child_process";
import { accessSync, constants, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { words } from "./main.js";
import { ask, download, HERE, intel, megabytes, SYSTEM } from "./system.js";

function run(program, args) {
  const said = spawnSync(program, args, { encoding: "utf8", windowsHide: true });
  if (said.error || said.status !== 0) throw new Error(`${program} ${args[0]} failed: ${said.error?.message ?? said.stderr.trim()}`);
  return said.stdout;
}

const SYSTEMS = {
  "win32-x64": {
    running: () => run(join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tasklist.exe"), ["/FI", "IMAGENAME eq tomada-desktop.exe", "/NH", "/FO", "CSV"]).includes("tomada-desktop.exe"),
    where: () => join(process.env.LOCALAPPDATA ?? "", "Tomada"),
    about: "It isn't signed yet. Where Smart App Control is on, Windows blocks it, and there is no way round that but turning Smart App Control off.",
    install(file, where) {
      // For this user only, without questions: they were asked here.
      run(file, ["/S"]);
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
        rmSync(fresh, { recursive: true, force: true });
        run("/usr/bin/ditto", [join(disk, "Tomada.app"), fresh]);
        run("/usr/bin/codesign", ["--verify", "--deep", "--strict", fresh]);
        // The old one goes only when the new one is whole.
        if (existsSync(where)) renameSync(where, join(work, "old.app"));
        renameSync(fresh, where);
      } finally {
        rmSync(fresh, { recursive: true, force: true });
        spawnSync("/usr/bin/hdiutil", ["detach", disk, "-force"]);
        rmSync(work, { recursive: true, force: true });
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
Your agent can use Tomada without the app: npx tomada setup`);
      return 1;
    }
    const here = process.platform === "darwin" ? "the Mac" : process.platform === "linux" ? "Linux" : SYSTEM;
    const names = { "win32-x64": "Windows 10 and 11 (64-bit)", "darwin-arm64": "Macs with Apple silicon" };
    const known = [...Object.keys(release.files), ...(release.byHand ?? [])].map((s) => names[s] ?? s).join(" and ");
    console.log(`Tomada ${release.version} has no app for ${here}${known ? `, only for ${known}` : ""}. Nothing was downloaded.`);
    if (process.platform === "linux") console.log("The engine works here without it: npx tomada setup");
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
  const work = mkdtempSync(join(tmpdir(), "tomada-app-"));
  try {
    const to = join(work, file.name);
    await download(file.url, to, file);
    const open = system.install(to, where);
    open();
    console.log("Tomada is installed and opens now. To update it later: npx tomada@latest app");
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  return 0;
}
