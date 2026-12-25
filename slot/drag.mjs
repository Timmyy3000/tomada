// drag.mjs: what a pointer finds at the end of the first clip. From sample.mjs: the sample film in the real app: from the first start, by hand, and by its sentences, without the speech model.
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
const FIRST = "What would you like to do first?";
spawn(process.execPath, [path.join(HERE, "samplemodel.mjs"), "8773"], { stdio: "ignore", windowsHide: true, detached: true }).unref();
const list = () => p.getByRole("region", { name: /Four things to try/ });
const length = async () => (await p.locator('[role=slider][aria-label="Playhead"]').getAttribute("aria-valuemax"));
try {
  await start(); check("the first start is there", await seen(FIRST, 60000)); await sleep(1500); await shot("first-start");
  await press("Open the sample film"); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); await list().waitFor({ timeout: 20000 }); await sleep(7000); await shot("sample-without-the-chat");
  const media = await p.getByText(/missing|can’t find/i).count(); check("its files are all there", media === 0);
  check("the sentences wait for the chat", await p.getByRole("button", { name: "“Cut the pauses and the ums”" }).isDisabled());
  const folder = path.join(process.env.USERPROFILE, "Documents", "Tomada", "Paper boat"); check("it is in the person's Tomada folder", fs.existsSync(path.join(folder, "Paper boat.toma")), fs.existsSync(folder) ? fs.readdirSync(folder).join(", ") : "no folder");
  const look = (x, y) => p.evaluate(([x, y]) => document.elementsFromPoint(x, y).slice(0, 5).map((e) => `${e.tagName}.${String(e.className?.baseVal ?? e.className).slice(0, 40)}[${[...e.attributes].filter((a) => /^data-|aria-label|role/.test(a.name)).map((a) => a.name + "=" + a.value).join(" ").slice(0, 70)}]`), [x, y]);
  await p.evaluate(() => { window.__ev = []; for (const n of ["pointerdown", "pointermove", "pointerup", "pointercancel", "lostpointercapture"]) window.addEventListener(n, (e) => window.__ev.length < 60 && window.__ev.push(`${n} ${Math.round(e.clientX)} b${e.buttons} ${e.target.dataset?.edge ?? e.target.className ?? ""}`.slice(0, 60)), true); });
  const clip = () => p.locator('[data-clip-id="harbour"]').first().boundingBox();
  for (const [inset, far, steps] of [[3, 20, 10], [2, 40, 20], [4, 60, 30]]) {
    const c = await clip(), x = c.x + c.width - inset, y = c.y + c.height / 2; say("clip", JSON.stringify(c), "under it:", (await look(x, y)).join("  >  "));
    await p.mouse.move(x - 30, y); await sleep(200); await p.mouse.move(x, y, { steps: 5 }); await sleep(300); await p.mouse.down(); await sleep(100); for (let i = 1; i <= steps; i++) { await p.mouse.move(x - (far * i) / steps, y); await sleep(25); } await shot(`pulling-${far}`); await p.mouse.up(); await sleep(2500);
    say("pulled", far, "px from", inset, "px in: now", JSON.stringify(await clip()), "| said:", (await p.locator("[role=status]").allInnerTexts()).join(" / ").slice(0, 200)); say("  ", (await p.evaluate(() => window.__ev.splice(0))).slice(0, 12).join(", "));
    await shot(`pulled-${far}`);
  }
  check("the first is marked", (await list().getByLabel("Done").count()) === 1);
} catch (e) { bad++; say("BROKE OFF", e.message.slice(0, 700)); await shot("broke-off").catch(() => {}); }
say(`${bad} wrong`); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f"], { stdio: "ignore" });
process.exit(bad ? 1 : 0);
