// setup.mjs: setting up the chat in the real app on a computer that has neither Claude Code nor Codex, with their own installers. Nobody signs in.
import { createRequire } from "node:module";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
const { chromium } = createRequire(import.meta.url)("playwright-core");
const APP = process.env.SLOT_APP, FILMS = process.env.SLOT_FILMS, OUT = process.env.SLOT_OUT;
fs.mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), T0 = Date.now();
const say = (...a) => { const l = `${((Date.now() - T0) / 1000).toFixed(0).padStart(4)} s  ${a.join(" ")}`; console.log(l); fs.appendFileSync(path.join(OUT, "results.txt"), l + "\n"); };
let bad = 0, n = 0;
const check = (what, ok, more = "") => { if (!ok) bad++; say(ok ? "good " : "WRONG", what, more); };
const ENV = { ...process.env, TOMADA_HOME: path.join(OUT, "home"), WEBVIEW2_USER_DATA_FOLDER: path.join(OUT, "profile") };
// This runs under PowerShell 7, whose module folders an older PowerShell can't use. A person's own window has none of it.
const PSENV = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^psmodulepath$/i.test(k)));
const ps = (command) => spawnSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command], { encoding: "utf8", timeout: 400000, env: PSENV });
const exe = path.join(process.env.USERPROFILE, ".local", "bin", "claude.exe"), standIn = exe.replace(/exe$/, "cmd");
check("neither is on this computer", spawnSync("where", ["claude"]).status !== 0 && spawnSync("where", ["codex"]).status !== 0);

spawn(path.join(APP, "tomada-desktop.exe"), [path.join(FILMS, "Tone.toma")], { env: ENV, detached: true, stdio: "ignore" }).unref();
let b, p;
for (let i = 0; i < 150 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9451").catch(() => sleep(400));
for (let i = 0; i < 100 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(300);
p.setDefaultTimeout(20000);
p.on("pageerror", (e) => { bad++; say("PAGE ERROR", e.message.slice(0, 300)); });
const shot = async (name) => { await sleep(500); await p.screenshot({ path: path.join(OUT, `${String(++n).padStart(2, "0")}-${name}.png`) }); };
const press = (name) => p.getByRole("button", { name, exact: true }).click();
const heading = (name, timeout = 20000) => p.getByRole("heading", { name }).waitFor({ timeout }).then(() => true, () => false);
const dialog = p.getByRole("dialog", { name: "Set up the chat" });

try {
  await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 });
  check("the empty chat leads to the setup", await heading("Say it, and it’s cut", 60000));
  await shot("empty-chat");
  await press("Set up the chat");
  await sleep(1500); await shot("choose");
  await press("Continue");
  check("nothing is there, so it goes to installing", await heading("Install Claude Code"));
  await sleep(2500); await shot("install");
  const line = await dialog.locator("code").innerText();
  await press("Copy");
  const copied = ps("Get-Clipboard").stdout.trim();
  check("Copy copies the line", copied === line, copied);
  let t = Date.now(), r = ps(copied);
  say(`the installer took ${((Date.now() - t) / 1000).toFixed(0)} s, exit ${r.status}, claude.exe there: ${fs.existsSync(exe)}`, r.status ? (r.stdout + r.stderr).slice(0, 700) : "");
  check("noticed though Tomada was running", await heading("Sign in to Claude", 15000), `${((Date.now() - t) / 1000).toFixed(0)} s after it began`);
  await sleep(4000); await shot("sign-in");
  // The line must work in a new window: Windows' own PATH of now, nothing of this one's.
  const signLine = await dialog.locator("code").innerText();
  const fresh = (line) => ps(`$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User'); ${line.replace("login", "--help")}; exit $LASTEXITCODE`);
  const tried = fresh(signLine);
  check("its line starts Claude Code in a new window", tried.status === 0 && !/not recognized/.test(tried.stderr), signLine);
  say("claude auth status ends with", spawnSync(exe, ["auth", "status"], { stdio: "ignore" }).status);
  await press("Cancel");

  await p.keyboard.press("Control+Comma");
  await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click();
  await sleep(800); await shot("settings-chat");
  await p.keyboard.press("Escape");
  await press("Set up the chat");
  await sleep(2500);
  check("the choice says that it's there", (await dialog.innerText()).includes("On this PC")); await shot("choose-found");
  await press("Continue");
  check("and passes over installing", await heading("Sign in to Claude"));

  // A stand-in that says it is signed in: nobody signs in here.
  const kept = path.join(path.dirname(exe), "kept.exe"); fs.renameSync(exe, kept); fs.writeFileSync(standIn, "@rem \"%~dp0kept.exe\"\r\n@if \"%1\"==\"--version\" echo 2.1.358 (Claude Code)\r\n@exit /b 0\r\n");
  check("noticed when it's signed in", await heading("The chat is ready", 15000));
  await shot("ready");
  await press("Done");
  fs.rmSync(standIn); fs.renameSync(kept, exe);
  await sleep(6000); await shot("chat-set-up");
  const box = p.getByRole("textbox", { name: "Request" });
  await box.fill("Cut every pause longer than a second");
  await p.getByRole("button", { name: "Send", exact: true }).click();
  const signIn = p.getByRole("button", { name: "Sign in", exact: true });
  check("the real one refuses, and the answer leads to the sign-in", await signIn.waitFor({ timeout: 90000 }).then(() => true, () => false));
  await shot("refused");
  if (await signIn.count()) { await signIn.click(); check("at its sign-in", await heading("Sign in to Claude")); await sleep(5000); await shot("sign-in-again"); check("which waits", (await dialog.innerText()).includes("Waiting for you to sign in")); }
  await press("Back");
  await dialog.getByRole("radio", { name: /^Codex/ }).check();
  await press("Continue");
  check("Codex next", await heading("Install Codex")); await sleep(2500); await shot("install-codex");
  t = Date.now(); r = ps(await dialog.locator("code").innerText());
  say(`Codex' installer took ${((Date.now() - t) / 1000).toFixed(0)} s, exit ${r.status}`, r.status ? r.stderr.slice(0, 300) : "");
  check("noticed too", await heading("Sign in to ChatGPT", 15000)); await sleep(3000); await shot("sign-in-codex");
  const codexLine = await dialog.locator("code").innerText(), triedCodex = fresh(codexLine);
  check("its line starts Codex in a new window", triedCodex.status === 0, codexLine);
  await press("Cancel");

  // Without a project, too: Settings says what is here, and that nobody is signed in.
  await press("New chat");
  const thread = p.getByTestId("agent-thread");
  check("a new chat says before any request that nobody is signed in", await thread.getByRole("note").filter({ hasText: /Claude Code isn’t signed in/ }).waitFor({ timeout: 15000 }).then(() => true, () => false), (await thread.innerText()).replace(/\s+/g, " ").slice(0, 200));
  await shot("new-chat-not-signed-in");
  // An agent from outside changes the film: its name in the line over the timeline and in the history.
  const mcp = spawn(path.join(APP, "tomada-mcp.exe"), ["--no-app", "--root", FILMS], { env: { ...process.env, PATH: APP + ";" + process.env.PATH, TOMADA_HOME: path.join(FILMS, "home") }, stdio: ["pipe", "pipe", "ignore"], windowsHide: true });
  let k = 0; const waiting = new Map();
  readline.createInterface({ input: mcp.stdout }).on("line", (l) => { const m = JSON.parse(l); waiting.get(m.id)?.(m.result); });
  const rpc = (method, params) => new Promise((ok) => { waiting.set(++k, ok); mcp.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
  await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } });
  mcp.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
  const call = async (name, a) => { const x = await rpc("tools/call", { name, arguments: { project: "Tone.toma", ...a } }); return x.structuredContent ?? JSON.parse(x.content[0].text); };
  const head = (await call("project_status", {})).head_revision;
  const done = await call("edit_apply", { expected_revision: head, ops: [{ op: "set_speed", clip: "v", speed: "1/1" }] });
  say("an edit as Claude Code:", JSON.stringify(done).slice(0, 160));
  await sleep(2500);
  check("the line names it", (await p.locator("[data-agent-line]").innerText().catch(() => "")).includes("Claude")); await shot("claude-in-the-line");
  await p.keyboard.press("Control+H"); await sleep(1500); await shot("claude-in-the-history");
  mcp.kill();
  await p.keyboard.press("Control+H");
  await p.getByRole("button", { name: "Back to projects" }).click().catch((e) => say("to Home:", e.message.slice(0, 120)));
  await sleep(2500); await p.keyboard.press("Control+Comma"); await sleep(400);
  await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await shot("settings-on-home");
  const said = await p.getByRole("dialog").innerText();
  check("Settings without a project knows both", !/Not installed|Looking for it/.test(said) && /Not signed in/.test(said), said.replace(/\s+/g, " ").slice(-260));
  const logos = await p.evaluate(() => [...document.querySelectorAll("svg:not(.lucide)")].map((s) => s.outerHTML.slice(0, 90)));
  say("pictures drawn by hand on the page:", logos.length, logos.slice(0, 5).join(" | "));
} catch (e) { bad++; say("BROKE OFF", e.message.slice(0, 600)); await shot("broke-off").catch(() => {}); }
const log = path.join(process.env.LOCALAPPDATA, "dev.tomada.desktop", "logs", "tomada.log");
if (fs.existsSync(log)) { const t = fs.readFileSync(log, "utf8"); fs.writeFileSync(path.join(OUT, "tomada-log.txt"), t); check("the log holds no address, key or token", !/@[a-z]+\.[a-z]|sk-|token=/i.test(t)); }
say(`${bad} wrong`); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f"], { stdio: "ignore" });
process.exit(bad ? 1 : 0);
