// first.mjs: the very first start of the real app, Help, and what is there after it.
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
let b, p;
async function start(file) {
  spawn(path.join(APP, "tomada-desktop.exe"), file ? [file] : [], { env: ENV, detached: true, stdio: "ignore" }).unref();
  b = p = null;
  for (let i = 0; i < 150 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9451").catch(() => sleep(400));
  for (let i = 0; i < 100 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(300);
  p.setDefaultTimeout(20000);
  p.on("pageerror", (e) => { bad++; say("PAGE ERROR", e.message.slice(0, 300)); });
}
const end = async () => { await b.close().catch(() => {}); spawnSync("taskkill", ["/im", "tomada-desktop.exe"], { stdio: "ignore" }); await sleep(4000); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f", "/t"], { stdio: "ignore" }); await sleep(2000); };
const shot = async (name) => { await sleep(500); await p.screenshot({ path: path.join(OUT, `${String(++n).padStart(2, "0")}-${name}.png`) }); };
const press = (name) => p.getByRole("button", { name, exact: true }).click();
const seen = (name, timeout = 20000) => p.getByRole("heading", { name }).waitFor({ timeout }).then(() => true, () => false);
const FIRST = "What would you like to do first?", HOME = "Drop videos to start";
const help = async (name) => { await press("Help"); await sleep(300); await p.getByRole("menuitem", { name, exact: true }).click(); };
try {
  await start();
  check("the first start asks what to do first", await seen(FIRST, 60000)); await sleep(1500); await shot("first-start");
  await press("Help"); await sleep(600); await shot("help"); await p.keyboard.press("Escape");
  await help("Keyboard shortcuts"); check("the shortcuts open on Home", await p.getByRole("dialog", { name: "Keyboard shortcuts" }).isVisible()); await sleep(400); await shot("shortcuts"); await p.keyboard.press("Escape");
  await press("Set up"); check("the chat's setup opens from here", await p.getByRole("dialog", { name: "Set up the chat" }).isVisible()); await p.keyboard.press("Escape");
  const lines = () => spawnSync("powershell", ["-NoProfile", "-c", "Get-CimInstance Win32_Process | ? { $_.CommandLine -match 'issues/new' -and $_.Name -notmatch 'powershell|node' } | % { $_.Name + ' ' + $_.CommandLine }"], { encoding: "utf8" }).stdout.trim();
  await help("Report a problem"); let t = ""; for (let i = 0; i < 12 && !t; i++) { await sleep(1000); t = lines(); }
  spawnSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(path.dirname(new URL(import.meta.url).pathname.replace(/^\/(\w:)/, "$1")), "win.ps1"), "picture", path.join(OUT, "report-in-the-browser.png")], { stdio: "ignore" });
  say("given to the browser:", decodeURIComponent(/https:\S+/.exec(t)?.[0] ?? "nothing").slice(0, 420), "| the page says:", (await p.locator("[role=alert]").allInnerTexts()).join(" "));
  check("our form is given to the browser, filled in", /Tomada.*Windows/.test(decodeURIComponent(t).replace(/\+/g, " ")));
  spawnSync("taskkill", ["/im", "msedge.exe", "/f"], { stdio: "ignore" });
  await end(); await start();
  check("not answered, it asks again at the next start", await seen(FIRST, 60000));
  await press("Skip"); check("after Skip there is Home", await seen(HOME)); await sleep(600); await shot("home-after-skip");
  await end(); await start();
  check("and it doesn't ask again", (await seen(HOME, 60000)) && !(await p.getByRole("heading", { name: FIRST }).count()));
  // Someone else's first start, who opens a film right away.
  await end(); ENV.WEBVIEW2_USER_DATA_FOLDER = path.join(OUT, "profile2"); ENV.TOMADA_HOME = path.join(OUT, "home2");
  await start(path.join(FILMS, "Tone.toma")); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 });
  await sleep(3000); await p.getByRole("button", { name: "Back to projects" }).click(); await sleep(2500);
  check("nor after a film was opened", !(await p.getByRole("heading", { name: FIRST }).count())); await shot("home-with-a-film");
} catch (e) { bad++; say("BROKE OFF", e.message.slice(0, 600)); await shot("broke-off").catch(() => {}); }
say(`${bad} wrong`); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f"], { stdio: "ignore" });
process.exit(bad ? 1 : 0);
