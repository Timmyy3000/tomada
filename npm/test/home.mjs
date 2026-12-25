/** A home of its own for the tests of `tomada setup`, with the real Claude Code and Codex. The test's arguments are the command to try. */
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";

export const WINDOWS = process.platform === "win32";
export const start = process.argv.slice(2).join(" ");
export const home = mkdtempSync(join(realpathSync(tmpdir()), "tomada setup Zoë "));
export const project = join(home, "project");
mkdirSync(project);
export const env = { ...process.env, HOME: home, USERPROFILE: home, CODEX_HOME: join(home, ".codex"), TOMADA_NPM_HOME: join(home, "tomada") };
for (const k of Object.keys(env)) if (/^CLAUDE/.test(k)) delete env[k];
export const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `:\n${detail}`}`);
  if (!ok) process.exit(1);
};
export const run = (line, more = {}) => {
  const said = spawnSync(line, { shell: true, env: { ...env, ...more }, cwd: project, encoding: "utf8", timeout: 300000 });
  return { ok: said.status === 0, text: `${said.stdout}${said.stderr}` };
};

export const claude = join(home, ".claude.json");
export const codex = join(home, ".codex", "config.toml");
export const saved = join(home, "tomada", "setup.json");
export const servers = () => JSON.parse(readFileSync(claude, "utf8")).mcpServers;
export const other = { type: "stdio", command: "other", args: ["--flag"], env: { KEY: "kept" } };
export const mine = { type: "stdio", command: "/old/tomada-mcp", args: ["--root", "/films"], env: { TOMADA_SECRET: "hush" } };
export const toml = '# a comment of the user\'s own\nmodel = "some-model" # and another\n\n[mcp_servers.other]\ncommand = "other"\n\n[mcp_servers.tomada]\ncommand = "/old/tomada-mcp"\nargs = ["--root", "/films"]\n\n[mcp_servers.tomada.env]\nTOMADA_SECRET = "hush"\n';
mkdirSync(join(home, ".codex"));
// Claude Code starts no server in a folder the person hasn't said they trust: in this home, the test's own.
export const trusted = { [project]: { hasTrustDialogAccepted: true }, [project.replaceAll("\\", "/")]: { hasTrustDialogAccepted: true } };
export const put = (entries) => writeFileSync(claude, JSON.stringify({ mcpServers: entries, projects: trusted }));
export const fresh = (entries, config = toml) => {
  put(entries);
  writeFileSync(codex, config);
  rmSync(join(home, "tomada", "setup.json"), { force: true });
};
export const untouched = (entries, config = toml) => isDeepStrictEqual(servers(), entries) && readFileSync(codex, "utf8") === config;
/** The engines in Tomada's folder, whole or not. */
export const copies = () => readdirSync(join(home, "tomada")).filter((name) => /^(engine|copying)-/.test(name));
export const done = () => {
  rmSync(home, { recursive: true, force: true, maxRetries: 5 });
  console.log("all of it");
};
