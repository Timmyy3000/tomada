// The built agent host (Windows), started in a project's folder that has settings and programs lying in it: it must use
// none of them, and nor may what it starts. Usage: bun scripts/check-agent-folder.mjs <tomada-agent.exe>
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const work = realpathSync(mkdtempSync(join(tmpdir(), "tomada-agent-folder-")));
const [project, tools] = ["project", "tools"].map((name) => join(work, name));
for (const dir of [project, tools]) mkdirSync(dir);
const mark = (name) => join(work, `${name}.txt`);
writeFileSync(join(project, "film.toma"), "");
writeFileSync(join(project, "bunfig.toml"), 'preload = ["./trial.js"]\n');
writeFileSync(join(project, "trial.js"), `require("node:fs").writeFileSync(${JSON.stringify(mark("settings"))}, "x");\n`);
writeFileSync(join(project, ".env"), "TOMADA_TRIAL=from-the-project\n");
writeFileSync(join(project, "node.cmd"), `@echo x> "${mark("program")}"\r\n`);
// As npm's scripts do: a program called by its name alone. The PATH here has none of that name.
writeFileSync(join(tools, "codex.cmd"), `@echo [%TOMADA_TRIAL%]> "${mark("asked")}"\r\n@node\r\n`);

// With the environment the app gives it (src-tauri/src/sidecar.rs).
const env = { ...process.env, PATH: [tools, join(process.env.SystemRoot, "System32")].join(";"), NoDefaultCurrentDirectoryInExePath: "1" };
for (const name of Object.keys(env)) if (name !== "PATH" && name.toUpperCase() === "PATH") delete env[name];
const host = spawn(resolve(process.argv[2]), ["--root", project], { cwd: project, env, stdio: ["pipe", "pipe", "inherit"] });
const ended = new Promise((done) => host.on("exit", done));
let said = "";
const answered = new Promise((done) => host.stdout.on("data", (d) => /"type":"models"/.test((said += d)) && done(true)));
host.stdin.write('{"cmd":"models","provider":"codex"}\n');
const answer = await Promise.race([answered, ended.then(() => false), new Promise((done) => setTimeout(done, 40_000, false))]);
host.stdin.end();
await Promise.race([ended, new Promise((done) => setTimeout(done, 5_000))]);
host.kill();

const wrong = [
  !answer && `the host didn't answer: ${said}`,
  !existsSync(mark("asked")) && "Codex's script wasn't started, so this shows nothing",
  existsSync(mark("settings")) && "it took its settings from the project's folder",
  existsSync(mark("asked")) && !readFileSync(mark("asked"), "utf8").startsWith("[]") && "it took its environment from the project's folder",
  existsSync(mark("program")) && "a program from the project's folder was started",
].filter(Boolean);
rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
if (wrong.length) {
  console.error(wrong.join("\n"));
  process.exit(1);
}
console.log("The agent host and what it starts use nothing from the project's folder.");
