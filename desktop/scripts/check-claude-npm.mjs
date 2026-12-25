// The built agent host (Windows) with Claude Code as `npm install -g` puts it there: Claude starts and says its models.
// No account is needed for that. Usage: bun scripts/check-claude-npm.mjs <tomada-agent.exe>
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

const VERSION = "2.1.358";
// A space in the path, as in many a person's name.
const work = realpathSync(mkdtempSync(join(tmpdir(), "tomada claude ")));
const [prefix, project, home, old] = ["npm", "project", "home", "old"].map((name) => join(work, name));
for (const dir of [prefix, project, home, old]) mkdirSync(dir);
// Before it on the PATH, one from when Claude was a script for Node: it can't be started, and is passed over.
writeFileSync(join(old, "node.exe"), "");
writeFileSync(join(old, "claude.cmd"), '@"%~dp0\\node.exe" "%~dp0\\cli.js" %*\r\n');
writeFileSync(join(project, "film.toma"), "");
const npm = spawnSync(`npm install -g --no-audit --no-fund --prefix "${prefix}" @anthropic-ai/claude-code@${VERSION}`, { shell: true, stdio: "inherit" });
if (npm.status !== 0) throw new Error("npm couldn't install Claude Code");

const env = { ...process.env, CLAUDE_CONFIG_DIR: home, CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", NoDefaultCurrentDirectoryInExePath: "1" };
for (const name of Object.keys(env)) if (name.toUpperCase() === "PATH") delete env[name];
env.PATH = [old, prefix, dirname(process.execPath), join(process.env.SystemRoot, "System32")].join(";");
const host = spawn(resolve(process.argv[2]), ["--root", project], { cwd: dirname(resolve(process.argv[2])), env, stdio: ["pipe", "pipe", "inherit"] });
let said = "";
const answered = new Promise((done) => host.stdout.on("data", (d) => /"type":"models".*\n/.test((said += d)) && done()));
host.stdin.write('{"cmd":"status"}\n{"cmd":"models","provider":"claude"}\n');
await Promise.race([answered, new Promise((done) => host.on("exit", done)), new Promise((done) => setTimeout(done, 60_000))]);
host.stdin.end();
await new Promise((done) => setTimeout(done, 2_000));
host.kill();
rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });

const models = said.split("\n").filter(Boolean).map((line) => JSON.parse(line)).find((o) => o.type === "models")?.models;
if (!models?.length) {
  console.error(`Claude Code ${VERSION} from npm didn't start: ${said}`);
  process.exit(1);
}
console.log(`Claude Code ${VERSION} from npm starts and offers ${models.length} models.`);
