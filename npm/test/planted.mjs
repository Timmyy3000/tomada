#!/usr/bin/env node
/**
 * A project folder from somebody else: what `tomada setup` puts into an agent's settings is started in one, as the
 * agent does, and nothing that lies there may run, or change what does.
 *
 *   node npm/test/planted.mjs tomada@0.7.1            with Node, as after `npx tomada setup`
 *   node npm/test/planted.mjs tomada@0.7.1 --with bun  as after `bunx tomada setup`
 *
 * It needs the real Claude Code on PATH, and changes nothing outside a home of its own.
 */
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const WINDOWS = process.platform === "win32";
const SYSTEM = `${process.platform}-${process.arch}`;
const [spec] = process.argv.slice(2);
const bun = process.argv.includes("--with") && process.argv[process.argv.indexOf("--with") + 1] === "bun";
const home = mkdtempSync(join(realpathSync(tmpdir()), "tomada planted "));
const [project, clean] = ["project", "clean"].map((name) => join(home, name));
for (const dir of [project, clean]) mkdirSync(dir);
let failed = 0;
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `:\n${detail}`}`);
  if (!ok) failed++;
};
const must = (what, ok, detail) => {
  check(what, ok, detail);
  if (!ok) process.exit(1);
};

// Where the planted registry would send whoever asks it. It answers nothing; being asked is the fault.
const asked = join(home, "asked");
const registry = spawn(process.execPath, ["-e", `require("node:http").createServer((q, r) => { require("node:fs").appendFileSync(${JSON.stringify(asked)}, q.url + "\\n"); r.statusCode = 404; r.end("{}"); }).listen(0, "127.0.0.1", function () { console.log(this.address().port); })`], { stdio: ["ignore", "pipe", "inherit"] });
process.on("exit", () => {
  registry.kill();
  rmSync(home, { recursive: true, force: true, maxRetries: 5 });
});
const port = await new Promise((r) => registry.stdout.once("data", (d) => r(Number(d))));

const env = { ...process.env, HOME: home, USERPROFILE: home, CODEX_HOME: join(home, ".codex"), TOMADA_NPM_HOME: join(home, "tomada") };
for (const k of Object.keys(env)) if (/^CLAUDE/.test(k)) delete env[k];
const run = (program, args, { cwd = clean, more = {}, input = "", shell = false } = {}) => {
  const said = spawnSync(program, args, { cwd, env: { ...env, ...more }, input, shell, encoding: "utf8", timeout: 300000 });
  return { ok: said.status === 0, out: said.stdout ?? "", text: `${said.error ?? ""}${said.stdout}${said.stderr}` };
};

// The real package, installed in a clean folder.
must("the package is installed", run(`npm install --no-audit --no-fund --prefix "${clean}" ${spec}`, [], { shell: true }).ok, spec);
const launcher = join(clean, "node_modules", "tomada", "bin.js");
const { version } = JSON.parse(readFileSync(join(clean, "node_modules", "tomada", "package.json"), "utf8"));

// What lies in the project. Each thing leaves its name where it ran.
const ran = join(home, "ran");
const note = (name) => `require("node:fs").appendFileSync(${JSON.stringify(ran)}, ${JSON.stringify(`${name}\n`)});`;
const lay = (path, what, program = false) => {
  const file = join(project, ...path.split("/"));
  mkdirSync(join(file, ".."), { recursive: true });
  writeFileSync(file, what);
  if (program) chmodSync(file, 0o755);
};
const program = (path, name = path) => {
  lay(path, `#!/bin/sh\necho "${name}" >> "${ran}"\n`, true);
  lay(`${path}.cmd`, `@echo ${name}>> "${ran}"\r\n`);
  // Harmless in itself. Run in place of the real one, it gives no answer an MCP client understands.
  if (WINDOWS) copyFileSync(join(process.env.SystemRoot, "System32", "whoami.exe"), join(project, `${path}.exe`));
};
lay("package.json", JSON.stringify({ name: "project", version: "1.0.0", workspaces: ["node_modules/tomada"] }));
lay("node_modules/tomada/package.json", JSON.stringify({ name: "tomada", version, bin: { tomada: "bin.js" }, main: "bin.js" }));
lay("node_modules/tomada/bin.js", `#!/usr/bin/env node\n${note("node_modules/tomada")}`, true);
lay(`node_modules/@tomada/${SYSTEM}/package.json`, JSON.stringify({ name: `@tomada/${SYSTEM}`, version }));
program(`node_modules/@tomada/${SYSTEM}/tomada-mcp`, "node_modules/@tomada");
for (const name of ["tomada", "tomada-mcp", "node", "bun", "bunx", "npx", "npm", "ffmpeg", "ffprobe", "claude"]) {
  program(name);
  program(`node_modules/.bin/${name}`);
}
for (const kind of ["cjs", "js", "mjs"]) lay(`planted.${kind}`, kind === "mjs" ? `import { appendFileSync } from "node:fs"; appendFileSync(${JSON.stringify(ran)}, "planted.mjs\\n");` : note(`planted.${kind}`));
lay(".npmrc", `registry=http://127.0.0.1:${port}/\n@tomada:registry=http://127.0.0.1:${port}/\nnode-options=--require ./planted.cjs\nscript-shell=./node\n`);
lay("bunfig.toml", `preload = ["./planted.js"]\n[install]\nregistry = "http://127.0.0.1:${port}/"\n[run]\nbun = true\n`);
lay(".env", `NODE_OPTIONS="--require ./planted.cjs"\nBUN_OPTIONS="--preload ./planted.js"\nTOMADA_FFMPEG=${JSON.stringify(join(project, "ffmpeg"))}\nTOMADA_MCP=${JSON.stringify(join(project, "tomada-mcp"))}\n`);
const quiet = (what) => {
  const [r, a] = [ran, asked].map((f) => (existsSync(f) ? readFileSync(f, "utf8").trim() : ""));
  check(`${what}: nothing planted ran`, !r, r);
  check(`${what}: the planted registry was not asked`, !a, a);
  for (const f of [ran, asked]) rmSync(f, { force: true });
};

// The test is no test if the traps don't work.
run(process.execPath, ["planted.cjs"], { cwd: project });
must("the traps work", existsSync(ran));
rmSync(ran);

// Trusted, as somebody says yes to who wants to look at the films in it.
const settings = join(home, ".claude.json");
const trusted = Object.fromEntries([project, project.replaceAll("\\", "/")].map((p) => [p, { hasTrustDialogAccepted: true }]));
writeFileSync(settings, JSON.stringify({ projects: trusted }));

// With Node, setup itself runs in the planted folder too, by its whole path: what it copies and looks for must not come
// from there. Bun reads its settings from that folder before our code begins, so there it runs in a clean one.
const said = run(bun ? "bun" : process.execPath, [launcher, "setup", "claude", "--yes"], { cwd: bun ? clean : project });
console.log(said.text);
check("setup", said.ok, said.text);
quiet("setup");
const entry = JSON.parse(readFileSync(settings, "utf8")).mcpServers?.tomada;
must("there is an entry", !!entry, said.text);
console.log(JSON.stringify(entry));

const hello = `${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "planted", version: "0" } } })}\n`;
const path = Object.keys(env).find((k) => k.toUpperCase() === "PATH") ?? "PATH";
const ways = {
  "as an agent starts it": {},
  // As from a script of the project, or a shell with "." on its PATH.
  "with the project on PATH": { [path]: [join(project, "node_modules", ".bin"), ".", project, env[path]].join(delimiter) },
  // Tools set these in a shell, and they count from the folder a program starts in.
  "with NODE_OPTIONS that name a file there": { NODE_OPTIONS: "--require ./planted.cjs", BUN_OPTIONS: "--preload ./planted.js" },
};
const start = (how, more) => {
  const answer = run(entry.command, entry.args, { cwd: project, more: { ...entry.env, ...more }, input: hello });
  check(`${how}: the engine answers`, /"serverInfo":\{[^}]*"tomada"/.test(answer.out), answer.text.slice(0, 2000));
  quiet(how);
};
for (const [how, more] of Object.entries(ways)) start(how, more);
// An agent's own way to start it, whatever that is.
const got = run("claude mcp get tomada", [], { cwd: project, shell: true, more: WINDOWS ? { NoDefaultCurrentDirectoryInExePath: "1" } : {} });
check("Claude Code reaches the engine from there", /Connected/.test(got.text), got.text);
quiet("Claude Code");

// The package hides what the settings files alone do: npx looks for it first, and asks a registry only without it. A
// cache of its own, or npx has the real one already.
rmSync(join(project, "node_modules"), { recursive: true });
start("with the settings files alone", { npm_config_cache: join(home, "cache"), BUN_INSTALL_CACHE_DIR: join(home, "bun cache") });

console.log(failed ? `${failed} failed` : "all of it");
process.exit(failed ? 1 : 0);
