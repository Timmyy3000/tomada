#!/usr/bin/env node
/**
 * The engine's copy that `tomada setup` makes: from one version to the next, with an agent running, with two settings
 * folders, and gone when nothing names it. The real Claude Code and Codex, in a home of its own.
 *
 *   node npm/test/copies.mjs npx -y tomada@0.7.2
 *
 * It also takes over what 0.6.0 put in, which it gets from npm's own registry.
 */
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmdirSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { delimiter, dirname, join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { WINDOWS, check, claude, codex, copies, done, env, fresh, home, mine, other, project, put, run, saved, servers, start, toml, trusted, untouched } from "./home.mjs";

let said;
/** A folder once more. Not cpSync, which ends Node on Windows for names outside ASCII. */
const twin = (from, to) => {
  mkdirSync(to, { recursive: true });
  for (const what of readdirSync(from, { withFileTypes: true })) (what.isDirectory() ? twin : copyFileSync)(join(from, what.name), join(to, what.name));
};

// From one version to the next. The older one's agent still runs, and so does its engine.
fresh({ other });
run(`${start} setup claude --yes`);
const newest = servers().tomada;
const older = join(home, "tomada", "engine-0.0.1");
twin(dirname(newest.command), older);
rmSync(dirname(newest.command), { recursive: true });
const was = { ...newest, command: newest.command.replace(dirname(newest.command), older) };
put({ other, tomada: was });
writeFileSync(saved, JSON.stringify({ claude: { put: was, before: null } }));
mkdirSync(join(home, "tomada", "copying-broken"));
const running = async (command) => {
  const engine = spawn(command, ["--root", home, "--no-app"], { stdio: ["pipe", "pipe", "ignore"] });
  engine.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "0" } } })}\n`);
  await new Promise((r) => engine.stdout.once("data", r));
  return { answers: () => new Promise((r) => (engine.stdout.once("data", () => r(true)), engine.once("exit", () => r(false)), engine.stdin.write('{"jsonrpc":"2.0","id":2,"method":"tools/list"}\n'))), end: () => new Promise((r) => (engine.once("exit", r), engine.stdin.end())) };
};
let engine = await running(was.command);
said = run(`${start} setup claude --yes`);
check("a newer version replaces the entry", said.ok && isDeepStrictEqual(servers().tomada, newest), said.text);
check("the older engine goes on, and a broken-off copy is gone", (await engine.answers()) && existsSync(was.command) && copies().length === 2, copies().join());
said = run(`${start} setup claude --yes`);
check("also after one more setup, which names it", (await engine.answers()) && existsSync(was.command) && said.text.includes(older), said.text);
await engine.end();
said = run(`${start} setup claude --yes`);
check("once it has ended, the next setup removes it", said.ok && copies().length === 1, `${copies().join()}\n${said.text}`);
engine = await running(newest.command);
said = run(`${start} setup --undo --yes`);
check("undo with the engine running takes out the entry and says what stays", said.ok && isDeepStrictEqual(servers(), { other }) && said.text.includes(dirname(newest.command)) && (await engine.answers()), said.text);
await engine.end();
said = run(`${start} setup --undo --yes`);
check("the next undo removes it", said.ok && !copies().length, `${copies().join()}\n${said.text}`);

// An older entry that somebody added to: undo brings it back, so the engine it names has to be there still.
fresh({ other });
run(`${start} setup claude --yes`);
twin(dirname(newest.command), older);
const theirs = { ...was, env: { ...was.env, MINE: "1" } };
put({ other, tomada: theirs });
writeFileSync(saved, JSON.stringify({ claude: { file: claude, put: was, before: null } }));
for (const _ of [1, 2]) said = run(`${start} setup claude --yes`);
check("a newer version replaces an entry that was added to", said.ok && isDeepStrictEqual(servers().tomada, newest), said.text);
said = run(`${start} setup --undo --yes`);
check("undo brings it back, with its engine", said.ok && isDeepStrictEqual(servers().tomada, theirs) && existsSync(was.command), said.text);
run("claude mcp remove --scope user tomada");
said = run(`${start} setup --undo --yes`);
check("which goes once nothing names it", said.ok && !copies().length, `${copies().join()}\n${said.text}`);

// An engine that doesn't start here is never given to an agent, however often one tries.
fresh({ other });
const dud = join(home, WINDOWS ? "dud.exe" : "dud");
if (WINDOWS) copyFileSync(join(process.env.SystemRoot, "System32", "whoami.exe"), dud);
else writeFileSync(dud, "#!/bin/sh\nexit 3\n", { mode: 0o755 });
said = run(`${start} setup claude --yes`, { TOMADA_MCP: dud });
check("an engine that doesn't start isn't put in", !said.ok && /doesn't start here/.test(said.text) && untouched({ other }) && !copies().length, said.text);
mkdirSync(dirname(newest.command));
copyFileSync(dud, newest.command);
said = run(`${start} setup claude --yes`, { TOMADA_MCP: dud });
check("nor when it is in place already", !said.ok && /doesn't start here/.test(said.text) && untouched({ other }), said.text);

// Something holds on to the folder in the moment of the swap: what was there comes back, and the next setup mends it.
const held = join(home, "held.cjs");
writeFileSync(held, `const fs = require("node:fs"), rename = fs.renameSync;
fs.renameSync = (from, to) => {
  if (/copying-[^\\\\/]*$/.test(from) && !from.endsWith("-old")) throw Object.assign(new Error("held"), { code: "EPERM" });
  return rename(from, to);
};
require("node:module").syncBuiltinESMExports();`);
said = run(`${start} setup claude --yes`, { NODE_OPTIONS: `--require "${held.replaceAll("\\", "/")}"` });
check("a swap that fails leaves what was there", !said.ok && /can't be put at/.test(said.text) && readFileSync(newest.command).equals(readFileSync(dud)) && copies().length === 1 && untouched({ other }), said.text);
said = run(`${start} setup claude --yes`);
check("and the next setup puts the right one in", said.ok && /Connected/.test(run("claude mcp get tomada").text), said.text);
run(`${start} setup --undo --yes`);

// Two settings folders of one agent. Each has its own way back.
const [one, two] = ["one", "two"].map((name) => ({ CLAUDE_CONFIG_DIR: join(home, name) }));
const its = (at) => JSON.parse(readFileSync(join(at.CLAUDE_CONFIG_DIR, ".claude.json"), "utf8")).mcpServers;
for (const at of [one, two]) {
  mkdirSync(at.CLAUDE_CONFIG_DIR);
  writeFileSync(join(at.CLAUDE_CONFIG_DIR, ".claude.json"), JSON.stringify({ mcpServers: at === two ? { other, tomada: mine } : { other }, projects: trusted }));
  said = run(`${start} setup claude --yes`, at);
  check("setup in a settings folder of its own", said.ok && isDeepStrictEqual(its(at).tomada, newest), said.text);
}
said = run(`${start} setup --undo --yes`, one);
check("undo in the first", said.ok && isDeepStrictEqual(its(one), { other }), said.text);
check("leaves the second working", /Connected/.test(run("claude mcp get tomada", two).text) && isDeepStrictEqual(its(two).tomada, newest));
said = run(`${start} setup --undo --yes`, two);
check("which has its own undo", said.ok && isDeepStrictEqual(its(two), { other, tomada: mine }) && !copies().length, said.text);

// One of them, spelled another way, is still one.
symlinkSync(one.CLAUDE_CONFIG_DIR, join(home, "uno"), "junction");
const uno = { CLAUDE_CONFIG_DIR: join(home, "uno") };
run(`${start} setup claude --yes`, one);
run(`${start} setup claude --yes --root "${project}"`, uno);
said = run(`${start} setup --undo --yes`, uno);
check("undo by another name of the settings folder", said.ok && isDeepStrictEqual(its(one), { other }) && !copies().length, said.text);

// A note of up to 0.7.1 doesn't say whose it is. It counts only where it fits.
fresh({ other });
const npx = { type: "stdio", command: "npx", args: ["-y", "tomada@0.6.0"], env: {} };
writeFileSync(join(one.CLAUDE_CONFIG_DIR, ".claude.json"), JSON.stringify({ mcpServers: { other, tomada: npx }, projects: trusted }));
writeFileSync(saved, JSON.stringify({ claude: { put: npx, before: mine } }));
run(`${start} setup claude --yes`);
said = run(`${start} setup --undo --yes`);
check("an old note for another settings folder isn't used here", said.ok && isDeepStrictEqual(servers(), { other }), said.text);
said = run(`${start} setup --undo --yes`);
check("and undo says that there is one", said.ok && /another settings folder/.test(said.text) && isDeepStrictEqual(servers(), { other }), said.text);
said = run(`${start} setup --undo --yes`, one);
check("it works in its own", said.ok && isDeepStrictEqual(its(one), { other, tomada: mine }), said.text);

// An older entry that came back in a second folder keeps its engine, whatever happens in the first.
run(`${start} setup claude --yes`);
twin(dirname(newest.command), older);
writeFileSync(join(two.CLAUDE_CONFIG_DIR, ".claude.json"), JSON.stringify({ mcpServers: { tomada: theirs }, projects: trusted }));
run(`${start} setup claude --yes`, two);
run(`${start} setup --undo --yes`, two);
for (const _ of [1, 2]) said = run(`${start} setup claude --yes`);
check("an entry that came back in a second folder keeps its engine", said.ok && isDeepStrictEqual(its(two).tomada, theirs) && existsSync(was.command), said.text);
rmSync(two.CLAUDE_CONFIG_DIR, { recursive: true });
said = run(`${start} setup --undo --yes`);
check("until that folder is gone", said.ok && !copies().length, `${copies().join()}\n${said.text}`);

// Tomada's folder, spelled another way.
fresh({ other });
run(`${start} setup claude --yes`);
const link = { TOMADA_NPM_HOME: join(home, "link") };
symlinkSync(join(home, "tomada"), link.TOMADA_NPM_HOME, "junction");
for (const more of [link, {}, link]) said = run(`${start} setup claude --yes`, more);
check("the folder by another name is the same folder", said.ok && existsSync(newest.command) && /Connected/.test(run("claude mcp get tomada").text), said.text);
run(`${start} setup --undo --yes`);
run(`${start} setup claude --yes`);
run(`${start} setup codex --yes`, link);
said = run(`${start} setup codex --undo --yes`, link);
check("undo by the one name leaves what the other needs", said.ok && existsSync(newest.command) && /Connected/.test(run("claude mcp get tomada").text), said.text);
writeFileSync(codex, "not [ toml");
said = run(`${start} setup --undo --yes`);
check("undo that can't read all settings leaves the engine, and says so", said.ok && isDeepStrictEqual(servers(), { other }) && copies().length === 1 && said.text.includes("were left in"), said.text);
writeFileSync(codex, toml);
said = run(`${start} setup --undo --yes`);
check("the next one removes it", said.ok && !copies().length, `${copies().join()}\n${said.text}`);
(WINDOWS ? rmdirSync : unlinkSync)(link.TOMADA_NPM_HOME);

// For a client that setup doesn't know. Its entry can't be seen, so its engine goes only when somebody says so.
fresh({ other });
const print = (more = "") => {
  const { status, stdout, stderr } = spawnSync(`${start} setup --print ${more}`, { shell: true, env, cwd: project, encoding: "utf8", timeout: 120000 });
  return { ok: status === 0, out: stdout, text: `${stdout}${stderr}` };
};
said = print(`--root "${project}"`);
check("print gives the entry as JSON and nothing else", said.ok && isDeepStrictEqual(JSON.parse(said.out), { mcpServers: { tomada: { command: newest.command, args: ["--root", project], env: newest.env } } }), said.text);
const noted = () => JSON.parse(readFileSync(saved, "utf8"));
check("and changes no agent's settings, but notes it", untouched({ other }) && isDeepStrictEqual(noted(), { printed: [newest.command] }));
engine = await running(newest.command);
check("the engine it names answers", await engine.answers());
await engine.end();
check("print doesn't mix with undo or a name", !print("--undo").ok && !print("claude").ok && existsSync(newest.command));
// As if a newer version came after it.
twin(dirname(newest.command), older);
writeFileSync(saved, JSON.stringify({ printed: [was.command] }));
for (const _ of [1, 2]) said = print();
check("a newer one is noted beside the older, once", said.ok && isDeepStrictEqual(noted(), { printed: [was.command, newest.command] }), said.text);
for (const _ of [1, 2]) said = run(`${start} setup claude --yes`);
check("setup never removes a copy that was printed", said.ok && existsSync(was.command), said.text);
said = run(`${start} setup claude --undo --yes`);
check("nor does the undo for one agent", said.ok && isDeepStrictEqual(servers(), { other }) && copies().length === 2, said.text);
said = run(`${start} setup --undo --dry-run`);
check("undo says what it would remove", said.ok && said.text.includes(was.command) && existsSync(was.command), said.text);
said = run(`${start} setup --undo`);
check("and doesn't without an answer", !said.ok && said.text.includes(was.command) && existsSync(was.command), said.text);
// An agent that is gone since doesn't stand in the way.
writeFileSync(saved, JSON.stringify({ ...noted(), codex: { file: codex, put: newest, before: null } }));
const bare = join(home, "bare");
if (!WINDOWS) {
  mkdirSync(bare);
  for (const name of ["node", "npx", "sh"]) symlinkSync(realpathSync(run(`command -v ${name}`).text.trim()), join(bare, name));
  said = run(`${start} setup --undo`, { PATH: bare });
  check("an agent that isn't installed any more is left out", !said.ok && /Codex\n  Left alone/.test(said.text) && said.text.includes(was.command), said.text);
}
writeFileSync(saved, JSON.stringify({ printed: noted().printed }));
said = run(`${start} setup --undo --yes`);
check("with one it does", said.ok && said.text.includes(was.command) && !copies().length, said.text);
if (!WINDOWS) {
  // With a note of up to 0.7.1, which doesn't say for which settings file it is.
  writeFileSync(saved, JSON.stringify({ codex: { put: npx, before: mine } }));
  said = run(`${start} setup --undo --yes`, { PATH: bare });
  check("and undo doesn't call it done, nor forget what was there", !said.ok && /Codex\n  Left alone/.test(said.text) && isDeepStrictEqual(noted().codex.before, mine), said.text);
}

// The entry of 0.6.0, which goes through npx.
fresh({ other });
const npmjs = { npm_config_registry: "https://registry.npmjs.org/" };
if (process.env.TOMADA_OLD !== "none") {
  said = run("npx -y tomada@0.6.0 setup claude --yes", npmjs);
  const old = servers().tomada;
  check("0.6.0 puts in npx", said.ok && old.args.includes("tomada@0.6.0"), said.text);
  said = run(`${start} setup claude`);
  check("this one shows the change, and changes nothing without an answer", !said.ok && said.text.includes("tomada@0.6.0") && isDeepStrictEqual(servers().tomada, old), said.text);
  said = run(`${start} setup claude --yes`);
  check("and replaces it", said.ok && isDeepStrictEqual(servers().tomada, newest), said.text);
  said = run(`${start} setup --undo --yes`);
  check("undo leaves neither", said.ok && isDeepStrictEqual(servers(), { other }) && !copies().length, said.text);
}

// The system's FFmpeg, through a link as Homebrew makes them, and gone later.
if (!WINDOWS) {
  fresh({ other });
  const [real, bin] = ["cellar", "bin"].map((name) => join(home, name));
  for (const dir of [real, join(real, "bin"), join(real, "lib"), bin]) mkdirSync(dir);
  for (const [name, from] of Object.entries({ ffmpeg: newest.env.TOMADA_FFMPEG, ffprobe: newest.env.TOMADA_FFPROBE })) {
    copyFileSync(from, join(real, "bin", name));
    symlinkSync(join(real, "bin", name), join(bin, name));
  }
  // The download for Linux looks for its libraries in ../lib.
  const lib = join(dirname(newest.env.TOMADA_FFMPEG), "..", "lib");
  if (existsSync(lib)) for (const name of readdirSync(lib).filter((n) => /^lib(av|sw)/.test(n))) copyFileSync(join(lib, name), join(real, "lib", name));
  said = run(`${start} setup claude --yes`, { PATH: [bin, env.PATH].join(delimiter) });
  check("the entry names the system's FFmpeg as it was found", said.ok && servers().tomada.env.TOMADA_FFMPEG === join(bin, "ffmpeg") && servers().tomada.env.TOMADA_FFPROBE === join(bin, "ffprobe"), JSON.stringify(servers().tomada));
  rmSync(bin, { recursive: true });
  const { command, args, env: own } = servers().tomada;
  writeFileSync(join(project, "clip.mp4"), "");
  const lines = [["initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "0" } }], ["tools/call", { name: "project_create", arguments: { project: "gone.toma", width: 64, height: 64, frame_rate: 30 } }], ["tools/call", { name: "media_import", arguments: { project: "gone.toma", path: "clip.mp4" } }]].map(([method, params], id) => JSON.stringify({ jsonrpc: "2.0", id, method, params }));
  const gone = spawnSync(command, [...args, "--no-app"], { cwd: project, env: { ...env, ...own }, input: `${lines.join("\n")}\n`, encoding: "utf8", timeout: 60000 });
  check("when it is gone, the engine says to run setup again, outside the project", /npx tomada setup.{0,200}outside/.test(gone.stdout), `${gone.stdout}${gone.stderr}`);
}
done();
