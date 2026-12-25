// ask-host.mjs <tomada-agent.exe> <folder> [script]: the agent host started in <folder>, asked for Codex's models: in which
// folder and with which setting it starts Codex's script. With a script of our own that says so, or with npm's.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const [exe, folder, script] = process.argv.slice(2), NAME = "NoDefaultCurrentDirectoryInExePath", tools = "C:\\tools";
mkdirSync(tools, { recursive: true });
writeFileSync(join(tools, "codex.cmd"), `@cd> C:\\out\\asked.txt\r\n@echo [%${NAME}%]>> C:\\out\\asked.txt\r\n@node --version >> C:\\out\\asked.txt 2>&1\r\n`);
for (const f of ["C:/out/asked.txt", "C:/out/marks.txt"]) rmSync(f, { force: true });
const env = { ...process.env };
for (const k of Object.keys(env)) if (k.toLowerCase() === NAME.toLowerCase()) delete env[k];
const path = Object.keys(env).find((k) => k.toUpperCase() === "PATH");
if (script === "own") env[path] = `${tools};${env[path]}`;
const host = spawn(exe, ["--root", folder], { cwd: folder, env, stdio: ["pipe", "pipe", "pipe"] });
let said = "", err = "";
host.stdout.on("data", (d) => (said += d));
host.stderr.on("data", (d) => (err += d));
host.stdin.write('{"cmd":"status"}\n{"cmd":"models","provider":"codex"}\n');
for (let i = 0; i < 60 && !/"type":"models"/.test(said); i++) await new Promise((r) => setTimeout(r, 500));
host.kill();
const read = (f) => (existsSync(f) ? readFileSync(f, "utf8").trim().replace(/\s*\r?\n\s*/g, " | ") : "nothing");
console.log(`ASKED with ${script === "own" ? "our script" : "npm's script"}: script said ${read("C:/out/asked.txt")}; marks: ${read("C:/out/marks.txt")}; the host: ${said.trim().replace(/\s+/g, " ").slice(0, 260)} ${err.slice(0, 200)}`);
