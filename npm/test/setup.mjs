#!/usr/bin/env node
/**
 * `tomada setup` against the real Claude Code and Codex, in a home of its own: what was there stays or comes back
 * exactly, whatever goes wrong in between, and the entry works.
 *
 *   node npm/test/setup.mjs npx -y tomada@0.4.2
 */
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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
said = run(`${start} setup --yes`);
check("a second setup has nothing to do", said.ok && /has this already/.test(said.text), said.text);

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
