#!/usr/bin/env node
/**
 * `tomada setup` against the real Claude Code and Codex, in a home of its own: what was there stays, the entry works,
 * and --undo leaves the files as they were.
 *
 *   node npm/test/setup.mjs npx -y tomada@0.4.0
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";

const start = process.argv.slice(2).join(" ");
const home = mkdtempSync(join(tmpdir(), "tomada setup "));
const env = { ...process.env, HOME: home, USERPROFILE: home, CODEX_HOME: join(home, ".codex"), TOMADA_NPM_HOME: join(home, "tomada") };
delete env.CLAUDE_CONFIG_DIR;
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `:\n${detail}`}`);
  if (!ok) process.exit(1);
};
const run = (line) => {
  const said = spawnSync(line, { shell: true, env, cwd: home, encoding: "utf8", timeout: 300000 });
  return { ok: said.status === 0, text: `${said.stdout}${said.stderr}` };
};

const claude = join(home, ".claude.json");
const codex = join(home, ".codex", "config.toml");
const servers = () => JSON.parse(readFileSync(claude, "utf8")).mcpServers;
const other = { type: "stdio", command: "other", args: ["--flag"], env: { KEY: "kept" } };
const toml = '# a comment of the user\'s own\nmodel = "some-model" # and another\n\n[mcp_servers.other]\ncommand = "other"\n\n[mcp_servers.tomada]\ncommand = "/old/tomada-mcp"\nargs = ["--root", "/films"]\n\n[mcp_servers.tomada.env]\nTOMADA_SECRET = "hush"\n';
mkdirSync(join(home, ".codex"));
writeFileSync(claude, JSON.stringify({ mcpServers: { other } }));
writeFileSync(codex, toml);

let said = run(`${start} setup --dry-run`);
check("a dry run changes nothing", said.ok && isDeepStrictEqual(servers(), { other }) && readFileSync(codex, "utf8") === toml, said.text);
said = run(`${start} setup`);
check("without an answer nothing is changed either", !said.ok && isDeepStrictEqual(servers(), { other }) && readFileSync(codex, "utf8") === toml, said.text);
said = run(`${start} setup --yes`);
console.log(said.text);
check("setup", said.ok, said.text);
check("it never shows a key", !said.text.includes("hush"));
check("Claude Code has the new server and the old one", isDeepStrictEqual(servers().other, other) && servers().tomada, readFileSync(claude, "utf8"));
const now = readFileSync(codex, "utf8");
check("Codex has the new server, the old one and the comments", now.includes("# a comment of the user's own") && now.includes("# and another") && now.includes("[mcp_servers.other]") && !now.includes("/old/tomada-mcp") && now.includes("[mcp_servers.tomada]"), now);
said = run("claude mcp get tomada");
console.log(said.text);
check("Claude Code reaches the server", /Connected/.test(said.text), said.text);
said = run(`${start} setup --yes`);
check("a second setup has nothing to do", said.ok && /has this already/.test(said.text), said.text);
said = run(`${start} setup --undo --yes`);
check("undo", said.ok, said.text);
check("Claude Code's servers are as before", isDeepStrictEqual(servers(), { other }), readFileSync(claude, "utf8"));
check("Codex's file is as before, to the byte", readFileSync(codex, "utf8") === toml, readFileSync(codex, "utf8"));
rmSync(home, { recursive: true, force: true, maxRetries: 5 });
