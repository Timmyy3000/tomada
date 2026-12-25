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
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmdirSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { delimiter, dirname, join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { WINDOWS, check, claude, codex, copies, done, env, fresh, home, mine, other, project, put, run, saved, servers, start, toml, trusted, untouched } from "./home.mjs";

let said;

// From one version to the next. The older one's agent still runs, and so does its engine.
fresh({ other });
run(`${start} setup claude --yes`);
const newest = servers().tomada;
const older = join(home, "tomada", "engine-0.0.1");
cpSync(dirname(newest.command), older, { recursive: true });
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
cpSync(dirname(newest.command), older, { recursive: true });
const theirs = { ...was, env: { ...was.env, MINE: "1" } };
put({ other, tomada: theirs });
writeFileSync(saved, JSON.stringify({ claude: { put: was, before: null } }));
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
for (const time of ["", ", nor the second time"]) {
  said = run(`${start} setup claude --yes`, { TOMADA_MCP: dud });
  check(`an engine that doesn't start isn't put in${time}`, !said.ok && /doesn't start here/.test(said.text) && untouched({ other }) && !copies().length, said.text);
}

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

// Tomada's folder, spelled another way.
fresh({ other });
run(`${start} setup claude --yes`);
const link = { TOMADA_NPM_HOME: join(home, "link") };
symlinkSync(join(home, "tomada"), link.TOMADA_NPM_HOME, "junction");
for (const more of [link, {}, link]) said = run(`${start} setup claude --yes`, more);
check("the folder by another name is the same folder", said.ok && existsSync(newest.command) && /Connected/.test(run("claude mcp get tomada").text), said.text);
writeFileSync(codex, "not [ toml");
said = run(`${start} setup --undo --yes`);
check("undo that can't read all settings leaves the engine, and says so", said.ok && isDeepStrictEqual(servers(), { other }) && copies().length === 1 && said.text.includes("were left in"), said.text);
writeFileSync(codex, toml);
said = run(`${start} setup --undo --yes`);
check("the next one removes it", said.ok && !copies().length, `${copies().join()}\n${said.text}`);
(WINDOWS ? rmdirSync : unlinkSync)(link.TOMADA_NPM_HOME);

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
  for (const dir of [real, bin]) mkdirSync(dir);
  for (const [name, from] of Object.entries({ ffmpeg: newest.env.TOMADA_FFMPEG, ffprobe: newest.env.TOMADA_FFPROBE })) {
    copyFileSync(from, join(real, name));
    symlinkSync(join(real, name), join(bin, name));
  }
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
