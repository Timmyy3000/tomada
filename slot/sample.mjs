// sample.mjs: the sample film in the real app: from the first start, by hand, and by its sentences, without the speech model.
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
  await end();
  // Again, with a chat that works: a made-up model behind the real Claude Code.
  Object.assign(ENV, { CLAUDE_CONFIG_DIR: path.join(OUT, "claude"), ANTHROPIC_BASE_URL: "http://127.0.0.1:8773", ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", PATH: `${process.env.SLOT_CLAUDE};${process.env.PATH}` });
  await start(); await sleep(4000); await shot("home-with-the-sample");
  check("Home has it as the last film, after a restart too", await p.getByRole("heading", { name: "Paper boat" }).count().then((c) => c > 0), (await p.locator("main").innerText()).replace(/\s+/g, " ").slice(0, 120));
  await press("Help"); await p.getByRole("menuitem", { name: "Sample film", exact: true }).click(); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); await sleep(3000);
  await p.getByRole("button", { name: "Set up the chat", exact: true }).first().click(); await sleep(2500); await press("Continue"); await seen("The chat is ready"); check("ready, and it doesn't lead to the film that is open", !(await p.getByRole("button", { name: "Try it on the sample film" }).count())); await press("Done"); await sleep(3000); await shot("sample-with-the-chat");
  const before = await length();
  // By hand: the end of the first clip, to the left.
  const clip = p.locator('[data-clip-id="harbour"], [data-id="harbour"]').first(); const box = (await clip.count()) ? await clip.boundingBox() : null; say("the first clip:", JSON.stringify(box));
  if (box) { await p.mouse.move(box.x + box.width - 3, box.y + box.height / 2); await p.mouse.down(); for (let i = 1; i <= 10; i++) { await p.mouse.move(box.x + box.width - 3 - i * 2, box.y + box.height / 2); await sleep(30); } await p.mouse.up(); await sleep(2000); }
  check("the first is marked once the clip was shortened by hand", await list().getByLabel("Done").count().then((c) => c === 1)); await shot("one-done");
  await p.keyboard.press("Control+z"); await sleep(1500);
  await p.getByRole("button", { name: "“Cut the pauses and the ums”" }).click(); await p.getByText("7.6 seconds shorter").waitFor({ timeout: 90000 }); await sleep(2500);
  check("a click cuts the pauses and the ums", Number(await length()) < Number(before) - 150, `${before} -> ${await length()} frames`); await shot("pauses-cut");
  await p.getByRole("button", { name: "“Add captions”" }).click(); await p.getByText("The captions are there.").waitFor({ timeout: 90000 }); await sleep(2500);
  check("three are done", (await list().getByLabel("Done").count()) === 3); await shot("captions-made");
  await p.getByRole("button", { name: "“Make the title bigger and red”" }).click(); await p.getByText(/The title is bigger|went wrong/).first().waitFor({ timeout: 90000 }); await sleep(2500);
  check("all four are done", (await list().getByLabel("Done").count()) === 4 && (await list().innerText()).includes("All done"), (await p.getByTestId("agent-thread").innerText()).slice(-160).replace(/\s+/g, " "));
  await p.locator('[role=slider][aria-label="Playhead"]').focus(); await sleep(2500); await shot("title-bigger-and-red");
} catch (e) { bad++; say("BROKE OFF", e.message.slice(0, 700)); await shot("broke-off").catch(() => {}); }
say(`${bad} wrong`); spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f"], { stdio: "ignore" });
process.exit(bad ? 1 : 0);
