#!/usr/bin/env node
/**
 * `tomada setup` against the real Claude Code and Codex, in a home of its own: what was there stays or comes back
 * exactly, whatever goes wrong in between, and the entry works.
 *
 *   node npm/test/setup.mjs npx -y tomada@0.4.2
 *
 * It also takes over what 0.6.0 put in, which it gets from npm's own registry.
 */
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";

const WINDOWS = process.platform === "win32";
const start = process.argv.slice(2).join(" ");
const home = mkdtempSync(join(realpathSync(tmpdir()), "tomada setup "));
const project = join(home, "project");
mkdirSync(project);
const env = { ...process.env, HOME: home, USERPROFILE: home, CODEX_HOME: join(home, ".codex"), TOMADA_NPM_HOME: join(home, "tomada") };
for (const k of Object.keys(env)) if (/^CLAUDE/.test(k)) delete env[k];
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `:\n${detail}`}`);
  if (!ok) process.exit(1);
};
const run = (line, more = {}) => {
  const said = spawnSync(line, { shell: true, env: { ...env, ...more }, cwd: project, encoding: "utf8", timeout: 300000 });
  return { ok: said.status === 0, text: `${said.stdout}${said.stderr}` };
};

const claude = join(home, ".claude.json");
const codex = join(home, ".codex", "config.toml");
const saved = join(home, "tomada", "setup.json");
const servers = () => JSON.parse(readFileSync(claude, "utf8")).mcpServers;
const other = { type: "stdio", command: "other", args: ["--flag"], env: { KEY: "kept" } };
const mine = { type: "stdio", command: "/old/tomada-mcp", args: ["--root", "/films"], env: { TOMADA_SECRET: "hush" } };
const toml = '# a comment of the user\'s own\nmodel = "some-model" # and another\n\n[mcp_servers.other]\ncommand = "other"\n\n[mcp_servers.tomada]\ncommand = "/old/tomada-mcp"\nargs = ["--root", "/films"]\n\n[mcp_servers.tomada.env]\nTOMADA_SECRET = "hush"\n';
mkdirSync(join(home, ".codex"));
// Claude Code starts no server in a folder the person hasn't said they trust: in this home, the test's own.
const trusted = { [project]: { hasTrustDialogAccepted: true }, [project.replaceAll("\\", "/")]: { hasTrustDialogAccepted: true } };
const put = (entries) => writeFileSync(claude, JSON.stringify({ mcpServers: entries, projects: trusted }));
const fresh = (entries, config = toml) => {
  put(entries);
  writeFileSync(codex, config);
  rmSync(join(home, "tomada", "setup.json"), { force: true });
};
const untouched = (entries, config = toml) => isDeepStrictEqual(servers(), entries) && readFileSync(codex, "utf8") === config;
let said;

fresh({ other, tomada: mine });
said = run(`${start} setup --dry-run`);
check("a dry run changes nothing", said.ok && untouched({ other, tomada: mine }), said.text);
said = run(`${start} setup`);
check("without an answer nothing is changed either", !said.ok && untouched({ other, tomada: mine }), said.text);

// Inside a session Claude Code refuses to put an entry back.
const session = { CLAUDECODE: "1", CLAUDE_CODE_CHILD_SESSION: "1" };
said = run(`${start} setup claude --yes`, session);
check("an agent can't replace an entry it couldn't put back", !said.ok && /ordinary terminal/.test(said.text) && untouched({ other, tomada: mine }), said.text);

said = run(`${start} setup --yes`);
console.log(said.text);
check("setup", said.ok, said.text);
check("it never shows a key", !said.text.includes("hush"));
check("it names what the new entry won't set", said.text.includes("the variable TOMADA_SECRET"), said.text);
check("Claude Code has the new server and the old one", isDeepStrictEqual(servers().other, other) && !isDeepStrictEqual(servers().tomada, mine), readFileSync(claude, "utf8"));
const now = readFileSync(codex, "utf8");
check("Codex has the new server, the old one and the comments", now.includes("# a comment of the user's own") && now.includes("# and another") && now.includes("[mcp_servers.other]") && !now.includes("/old/tomada-mcp") && now.includes("[mcp_servers.tomada]"), now);
check("the entry goes through no shell", !["cmd", "cmd.exe"].includes(servers().tomada.command), servers().tomada);
said = run("claude mcp get tomada");
console.log(said.text);
check("Claude Code reaches the server", /Connected/.test(said.text), said.text);
check("the entry is the engine's copy, and nothing before it", dirname(dirname(servers().tomada.command)) === join(home, "tomada") && !servers().tomada.args.length, JSON.stringify(servers().tomada));
check("Codex starts the same", now.includes(JSON.stringify(servers().tomada.command)) || now.includes(`'${servers().tomada.command}'`), now);
check("the copy has its licenses", existsSync(join(dirname(servers().tomada.command), "licenses", "THIRD-PARTY.txt")));
const edited = spawnSync(process.execPath, [join(dirname(fileURLToPath(import.meta.url)), "first-edit.mjs"), "--work", join(home, "edit"), "--entry", claude], { env, encoding: "utf8", timeout: 300000 });
console.log(edited.stdout);
check("an edit and a render by the written entry, with no FFmpeg on PATH", edited.status === 0, edited.stderr);
said = run(`${start} setup --yes`);
check("a second setup has nothing to do", said.ok && /has this already/.test(said.text), said.text);
truncateSync(servers().tomada.command, 1000);
said = run(`${start} setup --yes`);
check("but it mends a copy that is damaged", said.ok && /Connected/.test(run("claude mcp get tomada").text), said.text);

const ours = servers();
said = run(`${start} setup --undo --yes claude`, session);
check("an agent's undo changes nothing, and says where it works", !said.ok && /ordinary terminal/.test(said.text) && isDeepStrictEqual(servers(), ours), said.text);
// What an older undo, or a crash, could leave: our entry gone and the person's not back.
run("claude mcp remove --scope user tomada");
said = run(`${start} setup claude --yes`, session);
check("a setup after that keeps what is saved", JSON.parse(readFileSync(saved, "utf8")).claude.before?.env.TOMADA_SECRET === "hush", said.text);
said = run(`${start} setup --undo --yes`);
check("undo", said.ok, said.text);
check("Claude Code's servers are as before", isDeepStrictEqual(servers(), { other, tomada: mine }), readFileSync(claude, "utf8"));
check("Codex's file is as before, to the byte", readFileSync(codex, "utf8") === toml, readFileSync(codex, "utf8"));
const copies = () => readdirSync(join(home, "tomada")).filter((name) => /^(engine|copying)-/.test(name));
check("and no engine is left", !copies().length, copies().join());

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
  const lines = [["initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "0" } }], ["tools/call", { name: "project_create", arguments: { project: "gone.toma", width: 64, height: 64, frame_rate: 30 } }], ["tools/call", { name: "media_import", arguments: { project: "gone.toma", path: "clip.mp4" } }]].map(([method, params], id) => JSON.stringify({ jsonrpc: "2.0", id, method, params }));
  const gone = spawnSync(command, [...args, "--no-app"], { cwd: join(home, "edit"), env: { ...env, ...own }, input: `${lines.join("\n")}\n`, encoding: "utf8", timeout: 60000 });
  check("when it is gone, the engine says to run setup again, outside the project", /npx tomada setup.{0,200}outside/.test(gone.stdout), `${gone.stdout}${gone.stderr}`);
}

// Broken off between the two steps, with nothing there.
fresh({ other, tomada: mine });
run(`${start} setup claude --yes`);
const kept = JSON.parse(readFileSync(saved, "utf8"));
writeFileSync(saved, JSON.stringify({ claude: { put: null, before: kept.claude.before } }));
put({ other });
said = run(`${start} setup --undo --yes`);
check("a setup that was broken off is undone", said.ok && isDeepStrictEqual(servers(), { other, tomada: mine }), said.text);

// A variable somebody added to our entry.
fresh({ other });
run(`${start} setup claude --yes`);
const added = servers();
added.tomada.env = { ...added.tomada.env, MINE: "1" };
put(added);
said = run(`${start} setup --undo --yes`);
check("an entry that was added to is left alone, and says what", !said.ok && /MINE/.test(said.text) && isDeepStrictEqual(servers(), added), said.text);

// What Codex's own command can't write.
for (const line of ["enabled = false", 'cwd = "/films"', 'enabled_tools = ["project_status"]', "startup_timeout_sec = 30", 'env_vars = ["HOME"]', "# why it is here"]) {
  const rich = toml.replace('args = ["--root", "/films"]\n', `args = ["--root", "/films"]\n${line}\n`);
  fresh({ other }, rich);
  said = run(`${start} setup codex --yes`);
  check(`an entry with ${line} isn't replaced`, !said.ok && untouched({ other }, rich) && /couldn't be put back/.test(said.text), said.text);
}
const web = '[mcp_servers.tomada]\nurl = "https://example.com/mcp"\n\n[mcp_servers.tomada.http_headers]\nX-Mine = "1"\n';
fresh({ other }, web);
said = run(`${start} setup codex --yes`);
check("nor one with headers", !said.ok && untouched({ other }, web), said.text);

// Two at once.
const sleeper = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"]);
const lock = join(home, "tomada", "setup.lock");
writeFileSync(lock, String(sleeper.pid));
fresh({ other });
said = run(`${start} setup claude --yes`);
check("a second setup at the same time is refused", !said.ok && /another setup is running/.test(said.text) && untouched({ other }), said.text);
await new Promise((r) => (sleeper.on("exit", r), sleeper.kill()));
said = run(`${start} setup claude --yes`);
check("one that was broken off doesn't stand in the way", said.ok && !existsSync(lock), said.text);
writeFileSync(saved, "{ half");
said = run(`${start} setup --undo --yes`);
check("notes that can't be read aren't taken for none", !said.ok && readFileSync(saved, "utf8") === "{ half", said.text);

// A folder whose name a shell would take apart, and programs lying in the project.
fresh({ other });
const odd = join(home, "R&D (new) films");
mkdirSync(odd);
if (WINDOWS) {
  // Harmless in itself, and never to be run: it leaves a note.
  for (const name of ["ffmpeg", "ffprobe", "npx", "node", "tomada", "bunx"]) writeFileSync(join(project, `${name}.cmd`), `@echo ran> "${join(home, "decoy-ran")}"\r\n`);
  const where = join(process.env.SystemRoot, "System32", "whoami.exe");
  for (const name of ["ffmpeg", "ffprobe", "tasklist"]) writeFileSync(join(project, `${name}.exe`), readFileSync(where));
}
const quiet = { NoDefaultCurrentDirectoryInExePath: "1" };
said = run(`${start} setup claude --yes --root "${odd}"`, quiet);
check("setup with a folder called R&D", said.ok && servers().tomada.args.includes(odd), said.text);
said = run("claude mcp get tomada", quiet);
check("and the server starts in it", /Connected/.test(said.text), said.text);
// As an agent starts it: without the variable, in the project's folder.
const { command, args, env: own } = servers().tomada;
const server = spawnSync(command, args, { cwd: project, env: { ...env, ...own }, input: "", encoding: "utf8", timeout: 120000, shell: false });
check("started as an agent does, it works in that folder", server.status === 0 && server.stderr.includes("R&D (new) films"), `${server.error ?? ""}${server.stderr}`);
if (WINDOWS) {
  check("no program lying in the project was run", !existsSync(join(home, "decoy-ran")));
  check("nor taken for FFmpeg", !server.stderr.includes("it doesn't run") && !server.stderr.includes("it has no"), server.stderr);
  mkdirSync(join(home, "100^ films"));
  said = run(`${start} setup claude --yes --root "${home}\\100^ films"`, quiet);
  check("a folder the shell would misread is refused", !said.ok && /can't be given a folder/.test(said.text), said.text);
}
rmSync(home, { recursive: true, force: true, maxRetries: 5 });
console.log("all of it");
