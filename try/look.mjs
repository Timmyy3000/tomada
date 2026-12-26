// look.mjs <part>: the new pieces of 0.9.1 in the installed app, with a picture of each. sounds: a made sound, heard, and a moment moved by hand. shot: a real shot from the chat.
import { createRequire } from "node:module";
import fs from "node:fs";
import { spawn } from "node:child_process";
const { chromium } = createRequire("C:/in/x.js")("playwright-core");
const [part] = process.argv.slice(2), sleep = (ms) => new Promise((r) => setTimeout(r, ms)), T = `${process.env.USERPROFILE}\\Documents\\Tomada`, APP = `${process.env.LOCALAPPDATA}\\Tomada`;
let b, p, c, bad = 0;
const check = (what, ok, more = "") => { if (!ok) bad++; console.log(ok ? "good " : "WRONG", what, more); };
for (let i = 0; i < 120 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(500));
for (let i = 0; i < 60 && !(p = b?.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(300);
p.setDefaultTimeout(15000); c = await p.context().newCDPSession(p);
p.on("pageerror", (e) => check("no error in the page", false, e.message.slice(0, 200)));
await c.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
const shot = async (n) => { fs.writeFileSync(`C:/out/${part}-${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64")); console.log("shot", n); };
const words = async (l) => (await (l ?? p.locator("body")).innerText()).replace(/\s*\n+\s*/g, " | ");
const step = async (n, f) => { try { await f(); } catch (e) { check(n, false, e.message.split("\n").slice(0, 3).join(" ")); await shot("failed-" + n).catch(() => {}); } };
const btn = (name) => p.getByRole("button", { name, exact: true });
/** An agent outside: an engine of its own on the project's folder. */
async function outside(...calls) {
  const e = spawn(`${APP}\\tomada-mcp.exe`, ["--no-app", "--root", T], { stdio: ["pipe", "pipe", "ignore"], env: { ...process.env, TOMADA_HOME: "C:\\out-home" }, windowsHide: true });
  let k = 0, buf = ""; const asked = new Map(), out = [];
  e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); asked.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
  await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "outside", version: "1" } });
  for (const [name, args] of calls) { const r = await rpc("tools/call", { name, arguments: typeof args === "function" ? args(out) : args }); const s = r.result?.structuredContent ?? JSON.parse(r.result.content[0].text); if (r.result?.isError) console.log("REFUSED", name, JSON.stringify(s).slice(0, 400)); out.push(s); }
  e.kill(); return out;
}
await sleep(5000);
const band = p.getByRole("complementary", { name: /Tomada counts/ }); if (await band.count()) await band.getByRole("button", { name: "OK" }).click();
await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); await sleep(3000);
const P = "By the sea.toma";

if (part === "sounds") {
  await step("made", async () => {
    const [s] = await outside(["project_status", { project: P }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label: "A title with a hit", ops: [
      { op: "set_moment", id: "beat", at: 4 },
      { op: "add_text", id: "title", text: "Paper boats", font: "DM Sans 700", size_px: 140, x: 960, y: 540, align: "center", color: "#ffffff", start: { moment: "beat" }, duration: 3 },
      { op: "set_sound", id: "hit", sound: "impact", track: 2, start: { moment: "beat" }, params: { weight: 0.8 } },
      { op: "add_effect", clip: "hit", effect: "room", id: "r", params: { size: 0.6, amount: 0.4 } },
      { op: "set_sound", id: "heart", sound: "heartbeat", track: 3, start: 6, duration: 5 }] })]);
    console.log("film at", s.head_revision);
    await p.locator("[data-moment=beat]").waitFor(); await sleep(5000); await shot("timeline");
    console.log("PICTURE", (await words()).slice(0, 1500));
    check("nothing is called missing", !/Missing media/.test(await words()));
  });
  await step("properties", async () => {
    const hit = p.getByRole("button", { name: /^Impact, A3/ }); await hit.click(); await sleep(800); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1200);
    await p.getByRole("button", { name: /^Sound/ }).last().click(); await sleep(800); await shot("properties"); console.log("PROPERTIES", (await words(p.locator("aside[aria-label='Right panels']"))).slice(0, 700));
    await p.getByRole("button", { name: /^Effects/ }).last().click(); await sleep(800); await shot("effects");
  });
  await step("heard", async () => {
    await p.evaluate(() => { const S = (window.__S = []), B = AudioBufferSourceNode.prototype, start = B.start; B.start = function (at = 0, ...x) { const d = this.buffer?.getChannelData(0); let top = 0; if (d) for (let i = 0; i < d.length; i += 7) top = Math.max(top, Math.abs(d[i])); S.push([at, d ? d.length / this.buffer.sampleRate : 0, top]); return start.call(this, at, ...x); }; });
    await p.locator('[role=slider][aria-label="Playhead"]').first().focus(); await p.keyboard.press("Home"); for (let i = 0; i < 3; i++) await p.keyboard.press("PageUp"); await p.evaluate(() => document.activeElement?.blur());
    await btn("Play").first().click(); await sleep(6000); await p.keyboard.press("Space"); await sleep(500);
    const s = await p.evaluate(() => window.__S); console.log("PIECES", s.length, JSON.stringify(s.slice(0, 30).map((x) => x.map((v) => +v.toFixed(2)))));
    check("the engine's mix plays, and it isn't silent", s.length > 3 && Math.max(...s.map((x) => x[2])) > 0.05); console.log("AFTER PLAY", (await words()).match(/can’t be played here|couldn’t get the sound/)?.[0] ?? "no complaint");
  });
  await step("moment", async () => {
    const mark = p.locator("[data-moment=beat]"), title = p.getByRole("button", { name: /^Paper boats, text/ }), at = async () => +(await mark.getAttribute("data-at")), box = async (l) => (await l.boundingBox()).x;
    const was = [await at(), await box(title), await box(p.getByRole("button", { name: /^Impact, A3/ }))], r = await mark.boundingBox();
    await p.mouse.move(r.x + 4, r.y + 8); await p.mouse.down(); for (let i = 1; i <= 12; i++) { await p.mouse.move(r.x + 4 + i * 10, r.y + 8); await sleep(30); } await sleep(500);
    await shot("drag"); check("the title goes along in the hand", (await box(title)) - was[1] > 90, String((await box(title)) - was[1]));
    const hitNow = await box(p.getByRole("button", { name: /^Impact, A3/ })); check("and so does the hit", Math.abs(hitNow - was[2] - ((await box(title)) - was[1])) < 3, String(hitNow - was[2]));
    await p.mouse.up(); await sleep(4000); await shot("dragged");
    const now = [await at(), await box(title), await box(p.getByRole("button", { name: /^Impact, A3/ }))]; console.log("MOVED", JSON.stringify([was, now]));
    check("the moment, the title and the hit are later by as much", now[0] > was[0] && Math.abs(now[1] - was[1] - (now[2] - was[2])) < 3 && now[1] - was[1] > 90);
    await p.keyboard.press("Control+z"); await sleep(3000); check("one undo takes it back", (await at()) === was[0], String(await at()));
  });
}
if (part === "shot") {
  const settings = async (tab) => { await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: tab, exact: true }).click(); await sleep(3500); }, panel = p.locator("aside[aria-label='Right panels']");
  await step("connect", async () => { await settings("Chat"); await btn("Connect Claude Code").click(); await sleep(4000); await p.keyboard.press("Escape"); await sleep(5000); await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1500); });
  await step("percent", async () => {
    await p.getByRole("textbox", { name: "Request" }).click(); await p.keyboard.insertText("Make a red cup that turns."); await sleep(500); await p.keyboard.press("Enter");
    const seen = [], T0 = Date.now(); let open = false;
    while (Date.now() - T0 < 12 * 60000) {
      const line = await panel.locator("article[aria-busy=true] summary").last().innerText({ timeout: 2000 }).catch(() => ""), at = +(/(\d+)%/.exec(line)?.[1] ?? NaN);
      if (at && at !== seen.at(-1)) { seen.push(at); if (seen.length === 3 || (at > 45 && !open)) { if (at > 45) { open = true; await panel.locator("article[aria-busy=true] summary").last().click(); await sleep(150); } globalThis.gap = await panel.locator("article[aria-busy=true] summary").last().evaluate((l) => { const t = [...l.querySelectorAll("span")].filter((e) => !e.children.length && /^(\d+%|\d+:\d\d)$/.test(e.textContent.trim())).map((e) => e.getBoundingClientRect()); return t.length === 2 ? Math.round(t[1].left - t[0].right) : -1; }).catch(() => undefined); await shot(`percent-${at}`); console.log("LINE", await words(panel.locator("article").last())); } }
      if (/The cup is ready/.test(await words(panel))) break;
      await sleep(120);
    }
    const gap = globalThis.gap; if (gap !== undefined) check("the percent stands beside the time", gap >= 0 && gap < 24, `${gap} px`);
    console.log("SEEN", seen.join(" ")); await sleep(1500); await shot("done"); const end = await words(panel.locator("article").last()); console.log("END", end);
    check("it showed how far it was, on the way up", seen.length > 5 && seen.every((x, i) => !i || x > seen[i - 1])); check("nothing of it stays", !/\d%/.test(end)); check("a refused step says why in a sentence", /Blender is not here yet/.test(end) && !/\{"error"/.test(end)); check("the shot is there", fs.existsSync(`${T}\\shots`), fs.existsSync(`${T}\\shots`) ? fs.readdirSync(`${T}\\shots`).join(" ") : "");
  });
}
/** A model of one triangle in two materials, the second without a name. */
function model() {
  const part = (material) => ({ attributes: { POSITION: 0 }, material }), json = JSON.stringify({ asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }], meshes: [{ primitives: [part(0), part(1)] }], materials: [{ name: "Body", doubleSided: true, pbrMetallicRoughness: { baseColorFactor: [1, 0, 0, 1], metallicFactor: 0 } }, { doubleSided: true, pbrMetallicRoughness: { baseColorFactor: [0, 0, 1, 1], metallicFactor: 0 } }], accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] }], bufferViews: [{ buffer: 0, byteLength: 36 }], buffers: [{ byteLength: 36 }] });
  const text = Buffer.from(json.padEnd(Math.ceil(json.length / 4) * 4)), head = Buffer.alloc(20), mid = Buffer.alloc(8), bin = Buffer.from(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]).buffer);
  [0x46546c67, 2, 28 + text.length + 36, text.length, 0x4e4f534a].forEach((v, i) => head.writeUInt32LE(v, i * 4)); mid.writeUInt32LE(36, 0); mid.writeUInt32LE(0x004e4942, 4); return Buffer.concat([head, text, mid, bin]);
}
if (part === "scene") {
  const now = async () => { const [s] = await outside(["project_status", { project: P, detail: "full" }]); return s.state.layers.find((l) => l.id === "ad").scene.parts; };
  let media;
  /** Until the viewer has the scene: how long that took, or what the app's log says when it doesn't come. */
  const drawn = async (what) => { const t = Date.now(); await sleep(1500); while (Date.now() - t < 240000 && (await p.getByText("Preparing preview…").count())) await sleep(500); const s = Math.round((Date.now() - t) / 1000), there = !(await p.getByText("Preparing preview…").count()); check(`the viewer has it: ${what}`, there, `${s} s`); if (!there) console.log("PAGE log", fs.readFileSync(`${process.env.LOCALAPPDATA}\\dev.tomada.desktop\\logs\\tomada.log`, "utf8").split("\n").slice(-15).join(" | ")); };
  await step("made", async () => {
    fs.writeFileSync(`${T}\\thing.glb`, model()); fs.mkdirSync(`${T}\\exports`, { recursive: true });
    const [s] = await outside(["project_status", { project: P, detail: "full" }], ["asset_import", { project: P, path: "thing.glb", kind: "model" }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label: "A screen in a scene", ops: [
      { op: "set_scene", layer: "ad", scene: { camera: { eye: [0.6, 0.7, 3.2], at: [0, 0.45, 0] }, ground: { kind: "table" }, parts: { screen: { shape: "box", size: [1.6, 0.9, 0.12], glow: 1, video: { media: o[0].media.find((m) => m.name === "Pier.mp4").hash } }, cup: { shape: "cylinder", size: [0.3, 0.4, 0.3], at: [1.1, 0, 0.4], color: "#1d4ed8" }, thing: { model: o[1].hash, at: [-1.1, 0, 0.3], scale: 0.6 } } } },
      { op: "set_layer", layer: "ad", start: 0, duration: 6 }] })]);
    media = Object.fromEntries(s.media.map((m) => [m.name, m.hash]));
    const bar = p.locator('[data-layer-bar][data-name="Ad"]').first(); await bar.waitFor(); await drawn("the scene"); await bar.click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1500); await shot("closed"); { const t = Date.now(); const [o] = await outside(["render_png", { project: P, frame: 0, output: "exports/alone.png" }]); console.log("PAGE alone", Math.round((Date.now() - t) / 1000), "s", JSON.stringify(o).slice(0, 200)); }
    console.log("PROPERTIES", (await words(p.locator("aside[aria-label='Right panels']"))).slice(0, 700));
  });
  const list = p.getByRole("list", { name: "In the scene" }), line = (n) => list.getByRole("button", { name: n, exact: false }).first();
  await step("video", async () => {
    await line("Screen").click(); await sleep(500); await shot("screen"); await list.getByRole("button", { name: /Video on Screen/ }).click(); await sleep(500); await shot("choose");
    await p.getByRole("option", { name: "Sunset.mp4", exact: true }).click(); await drawn("the other video"); await shot("other-video"); const v = (await now()).screen.video; console.log("PAGE video", JSON.stringify(v)); check("the other video is on the screen", v.media === media["Sunset.mp4"]);
  });
  await step("colours", async () => {
    await line("Cup").click(); const cup = list.getByRole("textbox", { name: "Colour of Cup", exact: true }); await cup.fill("ff8800"); await cup.press("Enter"); await sleep(4000); check("the cup is orange", (await now()).cup.color === "#ff8800");
    await line("Thing").click(); const one = list.getByRole("textbox", { name: "Colour of Material 1", exact: true }); await one.waitFor(); await shot("model"); await one.fill("00ff00"); await one.press("Enter"); await drawn("the colours"); await shot("coloured"); const t = (await now()).thing; console.log("PAGE thing", JSON.stringify(t.materials)); check("one material is green, and only that", t.materials["material-1"].color === "#00ff00" && !t.color && !t.materials.Body);
    await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Control+z"); await sleep(4000); check("one undo takes it back", !(await now()).thing.materials?.["material-1"]);
  });
}
if (part === "settings") {
  const nav = () => p.getByRole("navigation", { name: "Settings pages" });
  for (const theme of ["Dark", "Light"]) {
    await step(`pages ${theme}`, async () => {
      await p.keyboard.press("Control+Comma"); await nav().waitFor(); await nav().getByRole("button", { name: "General", exact: true }).click(); await p.getByRole("dialog").getByText(theme, { exact: true }).click(); await sleep(1200);
      for (const page of ["Project", "General", "Chat", "Keyboard shortcuts", "Monitoring", "Privacy", "About"]) {
        await nav().getByRole("button", { name: page === "About" ? /^About/ : page, exact: page !== "About" }).click(); await sleep(page === "Monitoring" ? 9000 : 900);
        if (page === "About") { await p.getByRole("button", { name: "Check for updates" }).click(); await p.getByText(/checked today at/).waitFor({ timeout: 30000 }); await sleep(600); }
        await shot(`${page.toLowerCase().replace(/ /g, "-")}-${theme.toLowerCase()}`); console.log("PAGE", page, await words(p.getByRole("dialog").locator("main")));
        if (page === "General") { await p.getByText("Play video without the graphics card", { exact: true }).last().scrollIntoViewIfNeeded(); await sleep(400); await shot(`general-foot-${theme.toLowerCase()}`); }
      }
      const back = p.getByRole("button", { name: /^Go back to/ });
      if (await back.count()) { await back.click(); await sleep(600); await shot(`back-${theme.toLowerCase()}`); const q = p.getByRole("alertdialog"); console.log("PAGE question", await words(q)); check("it says what may not open there, before the download", /may not open in/.test(await words(q))); await q.getByRole("button", { name: "Cancel" }).click(); await sleep(400); check("Settings is still there", (await nav().count()) === 1); } else check("there is a way back", false);
      check("the log button says what the log holds", /Never the names of your files/.test((await btn("Open log folder").getAttribute("title")) ?? ""));
      await p.keyboard.press("Escape"); await sleep(700);
    });
  }
}
console.log(bad ? `${bad} WRONG` : "ALL GOOD"); process.exit(bad ? 1 : 0);
