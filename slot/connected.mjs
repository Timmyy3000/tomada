// connected.mjs: someone who has used the chat before, with a gateway and key of their own (made up): nothing is worse for them. And a wide table in the narrow chat.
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
async function start(file, app = APP) {
  spawn(path.join(app, "tomada-desktop.exe"), file ? [file] : [], { env: ENV, detached: true, stdio: "ignore" }).unref();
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
const HERE = path.dirname(new URL(import.meta.url).pathname.replace(/^\/(\w:)/, "$1"));
spawn(process.execPath, [path.join(HERE, "tablemodel.mjs"), "8772"], { stdio: "ignore", windowsHide: true, detached: true }).unref();
Object.assign(ENV, { CLAUDE_CONFIG_DIR: path.join(OUT, "claude"), ANTHROPIC_BASE_URL: "http://127.0.0.1:8772", ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", PATH: `${process.env.SLOT_CLAUDE};${process.env.PATH}` });
try {
  // In the version people have: connected there, by hand.
  await start(path.join(FILMS, "Tone.toma"), process.env.SLOT_OLD); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); await sleep(6000);
  await p.keyboard.press("Control+Comma"); await p.getByRole("dialog").getByRole("button", { name: "Agent", exact: true }).click(); await sleep(1500);
  await p.getByRole("button", { name: "Connect Claude Code", exact: true }).click(); await sleep(6000); await shot("0.7.0-connected"); await p.keyboard.press("Escape"); await sleep(500);
  const kept = () => p.evaluate(() => JSON.stringify(Object.fromEntries(["tomada.providers", "tomada.agentModel"].map((k) => [k, localStorage.getItem(k)]))));
  say("0.7.0 keeps:", await kept()); await sleep(3000);
  await end(); await start(path.join(FILMS, "Tone.toma")); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 });
  say("the new one finds:", await kept());
  await sleep(9000); await shot("connected-before");
  const thread = p.getByTestId("agent-thread");
  check("no setup and no sign-in is asked of them", !/Set up the chat|isn’t signed in/.test(await thread.innerText()), (await thread.innerText()).replace(/\s+/g, " ").slice(0, 160));
  await p.getByRole("textbox", { name: "Request" }).fill("Find every um"); await press("Send");
  const table = thread.locator("table"); check("the chat works at once", await table.waitFor({ timeout: 90000 }).then(() => true, () => false));
  await sleep(1500); await p.mouse.move(300, 300); await shot("table");
  const box = await table.evaluate((t) => { const v = t.parentElement, w = v.parentElement; return { wide: t.scrollWidth, room: v.clientWidth, bar: getComputedStyle(w.querySelector('[data-axis="x"]')).opacity, mask: getComputedStyle(v).maskImage.slice(0, 90) }; });
  check("a wide table shows that it goes on", box.wide <= box.room || (box.bar === "1" && box.mask !== "none"), JSON.stringify(box));
  await table.evaluate((t) => (t.parentElement.scrollLeft = 9999)); await sleep(600); await shot("table-at-its-end");
  await p.keyboard.press("Control+Comma"); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await shot("settings");
  const said = (await p.getByRole("dialog").innerText()).replace(/\s+/g, " "); check("Settings says Connected", /Claude Code Connected/.test(said), said.slice(-200));
} catch (e) { bad++; say("BROKE OFF", e.message.slice(0, 600)); await shot("broke-off").catch(() => {}); }
say(`${bad} wrong`); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f"], { stdio: "ignore" });
process.exit(bad ? 1 : 0);
