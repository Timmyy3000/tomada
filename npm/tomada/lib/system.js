import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { createWriteStream, lstatSync, readdirSync, readFileSync, realpathSync, rmdirSync, statSync, unlinkSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { delimiter, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
export const HERE = dirname(dirname(fileURLToPath(import.meta.url)));
export const VERSION = JSON.parse(readFileSync(join(HERE, "package.json"), "utf8")).version;
export const SYSTEM = `${process.platform}-${process.arch}`;
const EXE = process.platform === "win32" ? ".exe" : "";
export const exe = (name) => name + EXE;

/** On Windows "\\tools" is a folder of the drive one is on, which can be the project's. */
const whole = (dir) => isAbsolute(dir) && (process.platform !== "win32" || /^([a-z]:|[\\/])[\\/]/i.test(dir));

/** A folder without the links on the way to it: the project's can be spelled through one. */
export const real = (dir) => {
  try {
    return realpathSync.native(dir);
  } catch {
    return dir;
  }
};
const ofProject = (dir) => relative(dir, real(process.cwd())) === "" || relative(dir, process.cwd()) === "" || /[\\/]node_modules[\\/]\.bin[\\/]*$/i.test(dir);

/** The folders of PATH without the project's own. */
const folders = () => (process.env.PATH ?? "").split(delimiter).filter((dir) => whole(dir) && !ofProject(dir) && !ofProject(real(dir)));

/** The environment for a program that looks for another one itself, as an agent installed by npm does for Node: it finds none in the project. */
export function outside() {
  const PATH = Object.keys(process.env).find((name) => name.toUpperCase() === "PATH") ?? "PATH";
  return { ...process.env, [PATH]: folders().join(delimiter), NoDefaultCurrentDirectoryInExePath: "1" };
}

/**
 * A program on PATH, by its whole path, or null. Windows itself would look in the current folder first, which is the
 * person's project here: a program lying there must never be run in place of the real one. npx also puts the project's
 * node_modules/.bin on PATH before all else. The engine looks by the same rule (src/folder.rs).
 */
export function onPath(name, ends = process.platform === "win32" ? [".exe"] : [""]) {
  for (const dir of folders()) {
    for (const end of ends) {
      const file = join(dir, name + end);
      try {
        if (statSync(file).isFile()) return file;
      } catch {
        // Not here.
      }
    }
  }
  return null;
}

/** What a Mac is told that this Node can't run Tomada on. Node for Intel also runs on Apple silicon, translated. */
export function intel() {
  const said = spawnSync("/usr/sbin/sysctl", ["-n", "sysctl.proc_translated"], { encoding: "utf8" });
  if (said.stdout?.trim() === "1") return "this Node was made for Intel Macs, and Tomada needs the one for Apple silicon. Get it from https://nodejs.org or Homebrew, then run this again";
  return "Tomada needs a Mac with Apple silicon (M1 or newer). It doesn't run on Macs with an Intel chip";
}

/** The engine for this computer, from the small package npm chose for it. */
export function engine() {
  if (process.env.TOMADA_MCP) return process.env.TOMADA_MCP;
  try {
    return require.resolve(`@tomada/${SYSTEM}/${exe("tomada-mcp")}`);
  } catch {
    if (process.platform === "linux" && !process.report?.getReport().header.glibcVersionRuntime) throw new Error("the engine for Linux needs glibc, which this system (Alpine, for one) doesn't have");
    const { optionalDependencies = {} } = JSON.parse(readFileSync(join(HERE, "package.json"), "utf8"));
    if (optionalDependencies[`@tomada/${SYSTEM}`]) throw new Error(`the package @tomada/${SYSTEM} is missing. It comes with this one unless optional packages are left out: install again without --omit=optional or --no-optional`);
    const known = Object.keys(optionalDependencies).map((n) => n.replace("@tomada/", ""));
    if (process.platform === "darwin") throw new Error(intel());
    throw new Error(`there is no engine for ${SYSTEM} yet, only for ${known.join(" and ")}`);
  }
}

/** Where this package keeps what it downloads and what it needs to undo a setup. The app doesn't use it. */
export function home() {
  const env = process.env;
  if (env.TOMADA_NPM_HOME) return resolve(env.TOMADA_NPM_HOME);
  if (process.platform === "win32") return resolve(env.LOCALAPPDATA || join(homedir(), "AppData", "Local"), "Tomada", "npm");
  if (process.platform === "darwin") return join(homedir(), "Library", "Application Support", "Tomada", "npm");
  return resolve(env.XDG_DATA_HOME || join(homedir(), ".local", "share"), "tomada", "npm");
}

/**
 * Remove a file, or a folder with all in it, if it is there; throws where it can't. Not rmSync: some versions of Node
 * leave what has a name outside ASCII on Windows, such as a person's, and say nothing (nodejs/node#56049).
 */
export function remove(path) {
  const what = lstatSync(path, { throwIfNoEntry: false });
  if (!what) return;
  if (!what.isDirectory()) return unlinkSync(path);
  for (const name of readdirSync(path)) remove(join(path, name));
  rmdirSync(path);
}

/** Ask a yes or no question. Without a person at a terminal the answer is no. */
export async function ask(question, yes = false) {
  if (yes) return true;
  if (!process.stdin.isTTY || !process.stdout.isTTY) {
    console.log(`${question}\nNobody is here to answer, so nothing was done. Add --yes to agree.`);
    return false;
  }
  const line = createInterface({ input: process.stdin, output: process.stdout });
  try {
    return /^y(es)?$/i.test((await line.question(`${question} [y/N] `)).trim());
  } finally {
    line.close();
  }
}

/** How a person is told to run a command: an agent reads this too, and must not run npx where it works, in the project. */
export const byHand = (command) => `ask the person to run this in a terminal of their own, outside the project's folder: npx tomada ${command}`;

export const megabytes = (bytes) => `${Math.round(bytes / 1e6)} MB`;

/** Download `url` to `file` and keep it only if it is exactly what was expected. */
export async function download(url, file, { sha256, bytes }) {
  const answer = await fetch(url, { headers: { "User-Agent": "tomada-npm" } });
  if (!answer.ok || !answer.body) throw new Error(`${url} answered ${answer.status}`);
  const hash = createHash("sha256");
  const to = createWriteStream(file, { flags: "wx" });
  // Without a listener an error here, such as a full disk, would end the program. It is thrown below instead.
  let made = false;
  to.on("open", () => (made = true)).on("error", () => {});
  let done = 0;
  let shown = -1;
  try {
    for await (const part of answer.body) {
      done += part.length;
      if (done > bytes) throw new Error("the download is larger than it should be");
      hash.update(part);
      if (to.errored) throw to.errored;
      if (!to.write(part)) await once(to, "drain");
      const percent = Math.floor((100 * done) / bytes);
      if (process.stderr.isTTY && percent !== shown) process.stderr.write(`\r${(shown = percent)}% of ${megabytes(bytes)}`);
    }
    await new Promise((go, no) => to.end((e) => (e ? no(e) : go())));
    if (process.stderr.isTTY) process.stderr.write("\n");
    const got = hash.digest("hex");
    if (done !== bytes || got !== sha256) throw new Error(`the download isn't the expected file (SHA-256 ${got}, expected ${sha256}). Nothing of it was kept`);
  } catch (e) {
    to.destroy();
    if (!to.closed) await new Promise((go) => to.once("close", go));
    // Only what this call made: a file that was there already isn't its own.
    if (made) remove(file);
    throw e;
  }
}
