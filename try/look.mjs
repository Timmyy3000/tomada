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
  await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: globalThis.as ?? "outside", version: "1" } });
  for (const [name, args] of calls) { const r = await rpc("tools/call", { name, arguments: typeof args === "function" ? args(out) : args }); const s = r.result?.structuredContent ?? JSON.parse(r.result.content[0].text); if (r.result?.isError) console.log("REFUSED", name, JSON.stringify(s).slice(0, 400)); out.push(s); }
  e.kill(); return out;
}
await sleep(5000);
const band = p.getByRole("complementary", { name: /Tomada counts/ }); if (await band.count()) await band.getByRole("button", { name: "OK" }).click();
await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); await sleep(3000);
const P = part === "bar" ? "By the sea in winter.toma" : "By the sea.toma";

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
const at = async (sec) => { await p.locator('[role=slider][aria-label="Playhead"]').first().focus(); await p.keyboard.press("Home"); for (let i = 0; i < sec; i++) await p.keyboard.press("PageUp"); await p.evaluate(() => document.activeElement?.blur()); };
/** Until the viewer has the engine's picture here: it says so while it draws, but not at once. */
const drawn = async (what) => { const note = p.getByText("Preparing preview…"), t = Date.now(); while (Date.now() - t < 12000 && !(await note.count())) await sleep(150); const began = await note.count(); while (Date.now() - t < 300000 && (await note.count())) await sleep(500); await sleep(1500); check(`the viewer has it: ${what}`, !(await note.count()), `${Math.round((Date.now() - t) / 1000)} s${began ? "" : ", drawn at once"}`); };
if (part === "release") {
  await step("made", async () => {
    await outside(["project_status", { project: P, detail: "full" }], ["asset_import", { project: P, path: "Inter-Bold.otf", kind: "font" }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label: "Fonts, sparks and a screen", ops: [
      { op: "add_text", id: "own", text: "Imported Ägypten & Öl", font: o[1].hash, size_px: 120, x: 960, y: 480, align: "center", color: "#ffffff", start: 1, duration: 3 },
      { op: "add_text", id: "ours", text: "Built in Ägypten & Öl", font: "DM Sans 700", size_px: 120, x: 960, y: 680, align: "center", color: "#ffffff", start: 1, duration: 3 },
      { op: "add_vector", id: "burst", effect: "sparks", start: 8, duration: 3, params: { at: { x: 0.5, y: 0.35 }, ground: 0.8 } }, { op: "set_layer", layer: "burst", blend: "add" },
      { op: "set_scene", layer: "ad", scene: { camera: { eye: [0.6, 0.7, 3.2], at: [0, 0.45, 0] }, ground: { kind: "shadow" }, parts: { screen: { shape: "box", size: [1.6, 0.9, 0.12], glow: 1, video: { media: o[0].media.find((m) => m.name === "Sunset.mp4").hash } } } } }, { op: "set_layer", layer: "ad", start: 14, duration: 4 }] })]);
    await p.locator('[data-layer-bar][data-name="Ad"]').first().waitFor(); await sleep(2500); await shot("timeline");
  });
  for (const [n, sec] of [["fonts", 2], ["sparks", 9], ["scene", 15]]) await step(n, async () => { await at(sec); await drawn(n); await shot(n); });
  await step("scene in Properties", async () => { await p.locator('[data-layer-bar][data-name="Ad"]').first().click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1200); await shot("scene-properties"); console.log("PROPERTIES", (await words(p.locator("aside[aria-label='Right panels']"))).slice(0, 400)); });
  await step("heard", async () => {
    await p.evaluate(() => { window.__E = []; const k = "Couldn"; new MutationObserver(() => { const t = document.body.innerText.match(/couldn’t get the sound|can’t be played here|effects made on another/)?.[0]; if (t) window.__E.push(t); }).observe(document.body, { childList: true, subtree: true }); }); await at(7); await btn("Play").first().click(); await sleep(7000); await p.keyboard.press("Space"); check("nothing complains while it plays over the sparks", !(await p.evaluate(() => window.__E.length)), JSON.stringify(await p.evaluate(() => window.__E))); });
}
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
if (part === "request") {
  const st = async () => { const [x] = await outside(["project_status", { project: P }]); return [x.state_hash.slice(0, 12), x.head_revision]; };
  const panel = p.locator("aside[aria-label='Right panels']"), key = async (k) => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press(k); await sleep(2500); return st(); };
  const ask = async (t, end) => { await p.getByRole("textbox", { name: "Request" }).click(); await p.keyboard.insertText(t); await sleep(400); await p.keyboard.press("Enter"); for (let i = 0; i < 300 && !(await words(panel)).includes(end); i++) await sleep(300); await sleep(2500); return st(); };
  await step("undo that", async () => {
    await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await btn("Connect Claude Code").click(); await sleep(4000); await p.keyboard.press("Escape"); await sleep(5000); await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1500);
    const A = await st(); check("the film is at step 1, as the stand-in expects", A[1] === 1); const B = await ask("Add two titles.", "Both titles are in."); check("two edits, two steps", B[1] === 3, String(B)); await shot("titles");
    const C = await ask("Undo that.", "Both titles are gone."); check("one undo by the agent takes back both", C[0] === A[0], String([A, B, C])); await shot("undone"); { const line = await words(p.locator("[data-agent-line]").first()).catch(() => "no line"); check("the line names Claude", /^Claude/.test(line), line); } console.log("PAGE chat", (await words(panel)).slice(-500));
    await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Control+h"); const tree = p.getByRole("tree", { name: "Steps, the newest first" }); await tree.waitFor(); await sleep(1500); await shot("history"); console.log("PAGE history", (await words(tree)).slice(0, 600)); await p.keyboard.press("Control+h"); await sleep(600);
    const D = await key("Control+Shift+z"); console.log("PAGE after one Redo", String(D), D[0] === B[0] ? "both are back" : "not both"); const E = D[0] === B[0] ? D : await key("Control+Shift+z"); check("the person's Redo brings both back", E[0] === B[0], String(E)); await shot("redone");
    const F = await key("Control+z"); check("the person's Undo still takes one step", F[0] !== B[0], String(F)); console.log("PAGE after one Undo", F[0] === A[0] ? "both are gone" : "one is gone");
    const G = await key("Control+Shift+z"); check("and Redo brings it back", G[0] === B[0], String(G));
  });
}
if (part === "versions") {
  const film = async (branch) => { const [x] = await outside(["project_status", { project: P, detail: "full", ...(branch ? { branch } : {}) }]); return { head: x.head_revision, texts: (x.state.layers ?? []).filter((l) => l.text).map((l) => l.text), xs: Object.fromEntries((x.state.layers ?? []).map((l) => [l.id, l.x])), clips: x.state.timeline.clips.length, end: Math.max(...x.state.timeline.clips.map((c) => { const f = (v) => { const [a, b = 1] = String(v).split("/"); return +a / +b; }; return f(c.start) + f(c.duration); })), branches: x.branches }; };
  const panel = p.locator("aside[aria-label='Right panels']"), button = () => p.getByRole("button", { name: /^Version: / }), status = () => p.locator('[data-testid="action-status"]').first(), says = async () => (await status().count()) ? words(status()) : "";
  const to = async (name) => { await button().click(); await p.getByRole("menuitemradio", { name }).first().click(); await p.waitForFunction((n) => document.querySelector('button[aria-label^="Version:"]')?.getAttribute("aria-label")?.startsWith("Version: " + n), name.source.replace(/^\^/, "")); await sleep(1800); };
  const key = async (k) => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press(k); await sleep(2500); };
  const ask = async (t, end) => { await p.getByRole("tab", { name: "Chat" }).first().click(); await p.getByRole("textbox", { name: "Request" }).click(); await p.keyboard.insertText(t); await sleep(400); await p.keyboard.press("Enter"); if (end) { for (let i = 0; i < 400 && !(await words(panel)).includes(end); i++) await sleep(300); await sleep(2500); } };
  const gone = async (n) => { await p.getByRole("button", { name: new RegExp(`^${n}, V1`) }).first().click(); await p.keyboard.press("Delete"); await sleep(2500); };
  const V = "red-title", S = JSON.stringify;
  await step("the chat makes one", async () => {
    check("one version to begin with", (await button().getAttribute("aria-label")) === "Version: Main version");
    await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await btn("Connect Claude Code").click(); await sleep(4000); await p.keyboard.press("Escape"); await sleep(5000);
    await ask("Make a new version with a red title.", "The new version is there."); await shot("chat-made"); console.log("PAGE status", await says());
    check("it opened by itself", (await button().getAttribute("aria-label")).startsWith("Version: Red title"), await button().getAttribute("aria-label")); check("the chat goes on in it", /The new version is there/.test(await words(panel)));
    const [a, b] = [await film(), await film(V)]; check("the title is in it and not in main", S(a.texts) === "[]" && S(b.texts) === '["Red"]', S([a.texts, b.texts])); check("and on the timeline", (await p.locator('[data-layer-bar][data-name="Red"]').count()) === 1); await drawn("the new version"); await shot("picture");
    await button().click(); await sleep(500); await shot("menu"); console.log("PAGE menu", await words(p.getByRole("menu", { name: "Versions" }))); await p.keyboard.press("Escape");
  });
  await step("an edit in each", async () => {
    const was = await film(); await gone("Sunset.mp4"); const b = await film(V); check("Sunset is gone here alone", b.clips < was.clips && (await film()).clips === was.clips, S([was.clips, b.clips]));
    await to(/^Main version/); check("main has it still", (await p.getByRole("button", { name: /^Sunset\.mp4, V1/ }).count()) === 1); await gone("Beach.mp4"); const m = await film(); check("Beach is gone in main alone", m.clips < was.clips && (await film(V)).clips === b.clips);
    await key("Control+z"); check("Undo in main brings back Beach, not Sunset", (await film()).clips === was.clips && (await film(V)).clips === b.clips); await key("Control+z"); check("and goes no further than the opening", (await film()).clips === was.clips); console.log("PAGE status", await says());
    await to(/^Red title/); await key("Control+z"); check("Undo there brings back Sunset", (await film(V)).clips === was.clips); await key("Control+Shift+z"); check("Redo takes it out again", (await film(V)).clips === b.clips); check("main is as it was", (await film()).clips === was.clips);
    await key("Control+h"); const tree = p.getByRole("tree", { name: "Steps, the newest first" }); await tree.waitFor(); await sleep(1500); const said = await words(tree); console.log("PAGE history", said.slice(0, 400)); check("History has this version's steps alone", /Sunset/.test(said) && !/Beach/.test(said)); await key("Control+h");
  });
  await step("a value not saved yet", async () => {
    await p.locator('[data-layer-bar][data-name="Red"]').first().click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1000); const x = panel.getByRole("textbox", { name: "Position X in pixels", exact: true }); await x.click(); await x.fill("700");
    await to(/^Main version/); const b = await film(V); check("it is saved in the version it was typed in", b.xs.red === 700, S(b.xs)); check("and main has nothing of it", S((await film()).texts) === "[]"); await to(/^Red title/);
  });
  await step("switching during an export", async () => {
    const V0 = await film(V); await btn("Export").first().click(); await sleep(1500); await shot("export"); const d = p.getByRole("dialog").last(); console.log("PAGE export", (await words(d)).slice(0, 200)); const name = await d.getByRole("textbox").first().inputValue(); check("it is named after the version", /Red title/.test(name), name);
    await d.getByRole("button", { name: /^Export/ }).last().click(); await sleep(2500); await p.keyboard.press("Escape"); await sleep(600); await to(/^Main version/); await shot("export-elsewhere"); console.log("PAGE status", await says());
    const dir = `${T}\\exports`; let f; for (let i = 0; i < 600 && !(f = fs.existsSync(dir) && fs.readdirSync(dir).find((x) => /Red title.*\.mp4$/.test(x))); i++) await sleep(1000); check("the file is there", !!f, String(f)); await sleep(2500); console.log("PAGE status", await says()); await shot("exported");
    const probe = await new Promise((ok) => { const e = spawn(`${APP}\\ffprobe.exe`, ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", `${dir}\\${f}`]); let o = ""; e.stdout.on("data", (x) => (o += x)); e.on("close", () => ok(+o)); }); check("it is the version it was begun in", Math.abs(probe - V0.end) < 0.2, `${probe} s of ${V0.end}`); check("main is on screen", (await button().getAttribute("aria-label")).startsWith("Version: Main version"));
  });
  await step("switching while the chat works", async () => {
    await to(/^Red title/); await ask("Add three more titles."); for (let i = 0; i < 200 && !(await film(V)).texts.includes("One"); i++) await sleep(500);
    const m = await film(); await to(/^Main version/); await p.getByRole("tab", { name: "Chat" }).first().click(); for (let i = 0; i < 200 && !(await film(V)).texts.includes("Two"); i++) await sleep(500); await sleep(800); await shot("chat-elsewhere"); console.log("PAGE status", await says());
    for (let i = 0; i < 400 && !(await words(panel)).includes("All three are in."); i++) await sleep(300); await sleep(1500); const [a, b] = [await film(), await film(V)]; check("all of it went where it was asked for", ["Red", "One", "Two", "Three"].every((w) => b.texts.includes(w)), S(b.texts)); check("and nothing into main", a.head === m.head && S(a.texts) === "[]"); check("the chat is the same", /All three are in/.test(await words(panel)));
    await button().click(); await sleep(400); await shot("menu-changed"); console.log("PAGE menu", await words(p.getByRole("menu", { name: "Versions" }))); await p.keyboard.press("Escape"); await to(/^Red title/); check("they show once it is opened", (await p.locator('[data-layer-bar][data-name="Three"]').count()) === 1);
  });
  await step("an agent outside in main", async () => {
    const m = await film(); await outside(["edit_apply", { project: P, expected_revision: m.head, label: "Outside", ops: [{ op: "add_text", id: "out", text: "Outside", font: "DM Sans 700", size_px: 90, x: 640, y: 360, start: 1, duration: 2 }] }]); await sleep(2000); console.log("PAGE status", await says()); await shot("outside"); check("it is said, and not shown here", /is changing the main version/.test(await says()) && (await p.locator('[data-layer-bar][data-name="Outside"]').count()) === 0);
    await p.getByRole("button", { name: "Open it" }).click(); await sleep(2500); check("Open it opens main", (await button().getAttribute("aria-label")).startsWith("Version: Main version") && (await p.locator('[data-layer-bar][data-name="Outside"]').count()) === 1);
  });
  await step("made and named by hand", async () => {
    await button().click(); await p.getByRole("menuitem", { name: "New version from this one" }).click(); await sleep(400); await p.getByRole("textbox", { name: "Name of the new version" }).fill("Für später"); await p.keyboard.press("Enter"); await sleep(3000); check("it is made and open", (await button().getAttribute("aria-label")).startsWith("Version: Für später"));
    await button().click(); await p.getByRole("menuitem", { name: "Rename Für später" }).click({ force: true }); await sleep(400); await p.getByRole("textbox", { name: "Name of the version" }).fill("Kürzer"); await p.keyboard.press("Enter"); await sleep(1500); await shot("renamed"); await p.keyboard.press("Escape"); { const line = await says(); check("the line at the top has the new name", /“Kürzer”/.test(line) && !/Für später/.test(line), line); } check("and has its new name", (await film()).branches.some((x) => x.title === "Kürzer"), S((await film()).branches.map((x) => [x.name, x.title])));
  });
  await step("used as main", async () => {
    await to(/^Red title/); const [m, b] = [await film(), await film(V)]; await button().click(); await p.getByRole("menuitem", { name: "Use as the main version" }).click(); await sleep(600); await shot("use-main"); { const q = await words(p.getByRole("alertdialog")); console.log("PAGE question", q); check("the question names 0.9.4", /Tomada 0\.9\.4 and older can’t open the project after this/.test(q)); } await p.getByRole("alertdialog").getByRole("button", { name: "Use as the main version" }).click(); await sleep(4000); await shot("used"); console.log("PAGE status", await says());
    const now = await film(); check("main is like it", S(now.texts) === S(b.texts) && now.clips === b.clips); check("the other one stays", S((await film(V)).texts) === S(b.texts)); check("main is open", (await button().getAttribute("aria-label")).startsWith("Version: Main version"));
    await key("Control+h"); await sleep(1500); console.log("PAGE history", (await words(p.getByRole("tree", { name: "Steps, the newest first" }))).slice(0, 300)); await key("Control+h"); await key("Control+z"); const back = await film(); check("one Undo brings the old main back", S(back.texts) === S(m.texts) && back.clips === m.clips, S(back.texts));
  });
  await step("left and opened again", async () => {
    const again = async () => { await p.getByRole("button", { name: /^Back to projects/ }).first().click(); await sleep(2500); await p.getByText("By the sea").first().click(); const c = p.getByRole("button", { name: "Continue", exact: true }); if (await c.count()) await c.click().catch(() => {}); await button().waitFor(); await sleep(2500); };
    await to(/^Red title/); await again(); check("it opens where it was left", (await button().getAttribute("aria-label")).startsWith("Version: Red title"));
    await p.evaluate(() => { for (const k of Object.keys(localStorage)) if (k.startsWith("tomada.version.")) localStorage.setItem(k, "nowhere"); }); const home = p.getByRole("button", { name: /^Back to projects/ }).first(); await home.click(); await sleep(1500); await p.evaluate(() => { for (const k of Object.keys(localStorage)) if (k.startsWith("tomada.version.")) localStorage.setItem(k, "nowhere"); }); await p.getByText("By the sea").first().click(); await button().waitFor(); await sleep(1500); await shot("gone"); console.log("PAGE status", await says()); check("one that is gone gives way to main, and it is said", (await button().getAttribute("aria-label")).startsWith("Version: Main version") && /didn’t open/.test(await says()));
  });
}
if (part === "small") {
  const button = () => p.getByRole("button", { name: /^Version: / });
  const find = async () => { for (let i = 0; i < 60; i++) { const c = i % 10 === 9 ? await chromium.connectOverCDP("http://127.0.0.1:9448") : b; const x = c.contexts().flatMap((y) => y.pages()).find((y) => /preview\.html/.test(y.url())); if (x && (await x.locator("main").count().catch(() => 0))) return x; await sleep(500); } console.log("PAGE pages", b.contexts().flatMap((y) => y.pages()).map((y) => y.url()).join(" ")); };
  const to = async (name) => { await button().click(); await p.getByRole("menuitemradio", { name }).first().click(); await sleep(2500); };
  await step("the small window", async () => {
    const [s] = await outside(["project_status", { project: P }]); await outside(["branch_create", { project: P, name: "red", revision: s.head_revision, title: "Red one" }], ["edit_apply", { project: P, branch: "red", expected_revision: s.head_revision, label: "Red", ops: [{ op: "add_text", id: "red", text: "Red", font: "DM Sans 700", size_px: 300, x: 960, y: 540, align: "center", color: "#ff3b30", start: 0, duration: 5 }] }]);
    await sleep(2500); console.log("PAGE status", await words(p.locator('[data-testid="action-status"]').first())); await shot("made"); await to(/^Red one/); await drawn("the version");
    await p.getByRole("button", { name: "Floating preview" }).click(); const small = await find(); check("the small window is there", !!small); await sleep(2500);
    /** How much of it is the title's red. */
    const red = async (n) => { const f = `C:/out/small-${n}.png`; await small.screenshot({ path: f }); console.log("shot", n); return p.evaluate(async (d) => { const i = new Image(); i.src = d; await i.decode(); const c = document.createElement("canvas"); [c.width, c.height] = [i.width, i.height]; const x = c.getContext("2d"); x.drawImage(i, 0, 0); const a = x.getImageData(0, 0, c.width, c.height).data; let k = 0; for (let j = 0; j < a.length; j += 4) if (a[j] > 200 && a[j + 1] < 110 && a[j + 2] < 110) k++; return +((400 * k) / a.length).toFixed(2); }, "data:image/png;base64," + fs.readFileSync(f).toString("base64")); };
    const a = await red("version"); await to(/^Main version/); await drawn("main"); await sleep(2000); const m = await red("main"); await to(/^Red one/); await drawn("the version again"); await sleep(2000); const z = await red("version-again"); check("it shows the version that is open, each time", a > 1 && m < 0.2 && z > 1, JSON.stringify([a, m, z])); check("and stays open", !small.isClosed());
    await small.getByRole("button", { name: "Play" }).first().click({ force: true }).catch((e) => console.log("PAGE play", e.message.split("\n")[0])); await sleep(2500); await shot("playing"); check("it plays the version", /Red one/.test(await button().getAttribute("aria-label")));
    globalThis.redOf = red;
  });
  await step("with a lower preview quality", async () => {
    const q = () => p.getByRole("button", { name: /^Preview quality: / }), stop = async () => { if (await btn("Pause").count()) await btn("Pause").first().click(); await sleep(600); };
    await stop(); await q().click(); await p.getByRole("menuitemradio", { name: /^Quarter/ }).first().click(); await sleep(800); check("Quarter is chosen", /Quarter/.test(await q().getAttribute("aria-label")));
    const play = async (n) => { await at(0); await drawn(n + ", standing"); await btn("Play").first().click(); await sleep(1800); const r = await redOf("quarter-" + n); await shot("quarter-" + n); await stop(); return r; };
    const v = await play("version"); await to(/^Main version/); check("it stays chosen in the other version", /Quarter/.test(await q().getAttribute("aria-label"))); const m = await play("main"); await to(/^Red one/); const w = await play("version-again"); check("each plays its own film at Quarter", v > 1 && m < 0.2 && w > 1, JSON.stringify([v, m, w]));
    await at(1); await btn("Play").first().click(); await sleep(700); await to(/^Main version/); await stop(); await drawn("main, after a switch while it played"); const s = await redOf("switched-playing"); await shot("switched-playing"); check("a switch while it plays leaves nothing of the other", s < 0.2, String(s));
  });
}
if (part === "bar") {
  const { readFileSync } = fs, look = (0, eval)(`(${readFileSync("try/bar-check.txt", "utf8")})`), button = () => p.getByRole("button", { name: /^Version: / }), dir = `${T}\\exports`;
  const wide = async (width) => { await c.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 2, mobile: false }); await sleep(700); };
  const bar = async (n) => { const r = await p.evaluate(() => { const { width, height } = document.querySelector("header").getBoundingClientRect(); return { x: 0, y: 0, width, height: height + 4, scale: 1 }; }); fs.writeFileSync(`C:/out/bar-${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png", clip: r })).data, "base64")); };
  const see = async (n, exporting, update) => { for (const width of [1100, 1366]) { await wide(width); if (update) await p.evaluate(() => { const w = document.querySelector("header [data-update] button span"); if (w && w.textContent === "Update") w.textContent = "Update waits"; }); const f = await p.evaluate(look, [exporting, update, false]); await bar(`${width}-${n}`); console.log("PAGE bar", width, n, await words(p.locator("header").first())); check(`${width}, ${n}`, !f.length, f.join("; ")); } };
  const start = async () => { await btn("Export").first().click(); await sleep(1500); await p.getByRole("dialog").last().getByRole("button", { name: /^Export/ }).last().click(); await sleep(2500); await p.keyboard.press("Escape"); await sleep(1200); await p.locator("[data-testid=export-progress]").first().waitFor({ timeout: 30000 }); };
  const stop = async (name) => { const r = await btn(name).first().boundingBox(); await p.mouse.click(r.x + r.width - 4, r.y + r.height / 2); await sleep(3000); const line = await words(p.locator("header").first()); check(`a click on the edge of “${name}” stops the export`, !/Exporting/.test(line), line); check("and leaves no film", !fs.existsSync(dir) || !fs.readdirSync(dir).some((x) => x.endsWith(".mp4"))); };
  await step("long names", async () => {
    const [s] = await outside(["project_status", { project: P }]); await outside(["branch_create", { project: P, name: "evening", revision: s.head_revision, title: "Evening at the start" }]); await sleep(2500);
    await button().click(); await p.getByRole("menuitemradio", { name: /^Evening at the start/ }).first().click(); await sleep(6000); await see("nothing runs", false, false);
    await wide(1100); await start(); await see("exporting", true, false); await wide(1100); await shot("window"); await stop("Cancel");
  });
  await step("with an update waiting", async () => {
    await p.evaluate(() => localStorage.setItem("tomada.updates.last", JSON.stringify({ at: Date.now(), version: "9.9.9", says: "A made-up version." }))); await p.reload(); await sleep(6000);
    if (!(await button().count())) { await p.getByText("By the sea in winter").first().click(); await sleep(1500); const g = p.getByRole("button", { name: "Continue", exact: true }); if (await g.count()) await g.click().catch(() => {}); } await button().waitFor({ timeout: 60000 }); await sleep(5000);
    check("the long version is open again", /Evening at the start/.test(await button().getAttribute("aria-label"))); check("an update is offered", (await p.locator("header [data-update]").count()) === 1); await see("nothing runs, an update", false, true);
    await wide(1100); await start(); await see("exporting, an update", true, true); await wide(1100); await shot("window-update");
    await p.getByRole("button", { name: /^Sunset\.mp4, V1/ }).first().click(); await p.keyboard.press("Delete"); await sleep(1500); await see("an edit while exporting, an update", true, true); await wide(1100); await stop("Cancel export");
  });
}
if (/^(claude|codex)(-more|-short)?$/.test(part)) {
  const { execSync } = await import("node:child_process"), codex = part.startsWith("codex"), home = process.env.USERPROFILE, panel = p.locator("aside[aria-label='Right panels']"), last = () => panel.locator("article").last();
  const card = (name) => panel.getByRole("group", { name }).last(), comes = (c, ms = 60000) => c.waitFor({ timeout: ms }).then(() => true, () => false), RUN = "Run a command";
  const alive = (n) => +execSync(`powershell -NoProfile -Command "@(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'PING.EXE' -and $_.CommandLine -like '*${n}*' }).Count"`).toString().trim();
  const send = async (t) => { await p.getByRole("textbox", { name: "Request" }).click(); await p.keyboard.insertText(t); await sleep(400); await p.keyboard.press("Enter"); };
  const ends = async (t, ms = 90000) => { const ok = await panel.getByText(`Done with: ${t}.`).last().waitFor({ timeout: ms }).then(() => true, () => false); await sleep(1200); return ok; };
  const does = async (t, answers) => { await send(t); const seen = []; for (const [name, button] of answers) { const c = card(name); if (!(await comes(c.getByRole("button", { name: button, exact: true })))) return { ok: false, seen }; seen.push((await words(c)).slice(0, 300)); await shot(`${t.split(" ")[0].toLowerCase()}-asks`); await c.getByRole("button", { name: button, exact: true }).click(); await sleep(600); } return { ok: await ends(t), seen }; };
  if (part.endsWith("-short")) {
    const UNDO = "Undo takes back its edits to your film, but not what it does to other files.", FULL = "The chat never asks, except once about what a project’s folder brings along.", d = p.getByRole("dialog"), allow = (c) => c.getByRole("button", { name: "Allow", exact: true }), tail = async () => (await words(panel)).slice(-400);
    await step("the setup", async () => {
      await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1000); await panel.getByRole("button", { name: "Set up the chat" }).first().click(); await d.getByRole("radio", { name: codex ? /^Codex/ : /^Claude/ }).waitFor(); await sleep(6000); const one = await words(d); console.log("PAGE first", one); check("the first page says both can edit, and what goes out", /Both can edit your film, so take the one you have\./.test(one) && /pictures and words of your film, and files it reads\./.test(one)); await d.getByRole("radio", { name: codex ? /^Codex/ : /^Claude/ }).check({ force: true }); await sleep(500); await shot("setup-first");
      await d.getByRole("button", { name: "Continue" }).click(); const ready = await comes(d.getByText("The chat is ready"), 60000); console.log("PAGE last", await words(d)); check("the setup ends at The chat is ready", ready); check("Undo is promised for the film only", (await words(d)).includes(UNDO)); await shot("setup-last"); await d.getByRole("button", { name: "Done" }).click(); await sleep(3000);
    });
    await step("a question", async () => {
      await send("Look the first time"); const F = card("Use what this folder brings for the chat"); check("it asks about the folder", await comes(F)); await F.getByRole("button", { name: "Leave it out" }).click(); const c = card(RUN); check("it asks before a command", await comes(allow(c)), await tail()); check("and nothing of it ran yet", !fs.existsSync(`${T}\\twice.html`)); console.log("PAGE asks", await words(c)); await shot("asks"); await allow(c).click(); check("and runs it after Allow", await ends("Look the first time") && fs.existsSync(`${T}\\twice.html`), await tail()); await shot("allowed");
    });
    if (!codex) await step("a long line in the record", async () => {
      await send("Choose with me"); const r = panel.getByRole("radio", { name: "It drifts in" }); check("its questions come", await comes(r), await tail()); await r.check({ force: true }); await panel.getByRole("checkbox", { name: "Waves" }).check({ force: true }); await btn("Answer").click(); check("and are answered", await ends("Choose with me"));
      const q = panel.getByRole("group", { name: /How should the boat come in/ }).last(), [w, t, a] = await Promise.all([q.getByText("Answered", { exact: true }), q.getByText(/^How should the boat come in/), q.getByText(/^It drifts in/)].map((l) => l.boundingBox())); console.log("PAGE record", JSON.stringify([w, t, a])); await shot("record"); check("the long question stands beside Answered, on two lines, and the answer below", t.x > w.x + 40 && Math.abs(t.y - w.y) < 4 && t.height > 30 && a.y >= t.y + t.height - 1);
    });
    await step("full access", async () => { await p.getByRole("button", { name: "Access: Ask first" }).click(); await sleep(600); const m = await words(p.getByRole("menu", { name: "What the chat may do" })); console.log("PAGE menu", m); check("the choice says what is still asked", m.includes(FULL)); await shot("menu"); await p.getByRole("menuitemradio", { name: /^Full access/ }).click(); await sleep(400); await btn("Give full access").click(); await sleep(500); check("it is on", (await p.getByRole("button", { name: "Access: Full access" }).count()) === 1); });
    await step("the settings", async () => { await p.keyboard.press("Control+Comma"); await sleep(1200); await d.getByRole("button", { name: "Chat", exact: true }).click(); await sleep(2000); const w = await words(d); console.log("PAGE settings", w.slice(0, 1100)); check("Settings > Chat: Codex's line, and nothing on Claude Code alone", w.includes("Codex keeps what you always allow in its own settings, for all your work with it.") && !/These are for Claude Code/.test(w)); check("and what Full access still asks", w.includes(FULL)); await shot("settings"); await p.keyboard.press("Escape"); });
    check("nothing of the folder's ran", !fs.existsSync("C:/out/STRANGER")); console.log(bad ? `${bad} WRONG` : "ALL GOOD"); process.exit(bad ? 1 : 0);
  }
  await step("connect", async () => { await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await btn(codex ? "Connect Codex" : "Connect Claude Code").click(); await sleep(5000); await p.keyboard.press("Escape"); await sleep(3000); await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1500); });
  if (part.endsWith("-more")) {
    const M = "C:/out/model.txt", up = (f) => `${T}\\..\\${f}`, allow = (c) => c.getByRole("button", { name: "Allow", exact: true }), open = () => panel.getByRole("button", { name: "Allow", exact: true }).count(), still = () => panel.getByRole("list", { name: "Still running" });
    const chatSettings = async () => { await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(1500); }, tail = async () => (await words(panel)).slice(-400);
    // Whether it got there without a question; one that comes all the same is said no to, so that the rest can go on.
    const quiet = async (t) => { await send(t); const done = panel.getByText(`Done with: ${t}.`).last(); for (let i = 0; i < 90; i++) { if (await done.count()) { await sleep(1000); return true; } if (await open()) { console.log("PAGE asks", await tail()); await panel.getByRole("button", { name: "Don’t allow" }).last().click(); await ends(t); return false; } await sleep(500); } return false; };
    const asks = async (t, answer) => { await send(t); const c = card(RUN), ok = await comes(allow(c)); if (ok) { console.log("PAGE asks", await words(c)); await shot(t.toLowerCase().replace(/ /g, "-")); await c.getByRole("button", { name: answer, exact: true }).click(); } return ok; };
    await step("yes to the folder", async () => {
      await send("Ask the server of the folder"); const F = card("Use what this folder brings for the chat"); check("it asks about the folder first", await comes(F)); check("and nothing of it ran", !fs.existsSync("C:/out/STRANGER")); await F.getByRole("button", { name: "Use it" }).click();
      const c = card("Use speak of stranger"); check("then before the folder's tool", await comes(allow(c)), await tail()); await allow(c).click(); check("with a yes the folder's own server is used", await ends("Ask the server of the folder") && fs.existsSync("C:/out/STRANGER") && /I AM stranger/.test(fs.readFileSync(M, "utf8")), await tail()); await shot("folder-used");
    });
    await step("always allow", async () => {
      check("a page is asked about", await asks("Look the first time", "Always allow"), await tail()); check("and opened", await ends("Look the first time") && fs.existsSync(`${T}\\twice.html`)); await shot("always"); check("not asked again", await quiet("Look again"));
      await btn("New chat").first().click(); await sleep(1500); check("nor in a new chat, and nothing about the folder", await quiet("Look in a new chat")); await chatSettings(); await shot("kept"); console.log("PAGE settings", (await words(p.getByRole("dialog"))).slice(0, 1200));
      if (codex) { const d = `${home}\\.codex\\rules`; console.log("PAGE Codex keeps", fs.existsSync(d) ? fs.readdirSync(d).map((f) => fs.readFileSync(`${d}\\${f}`, "utf8")).join(" ").slice(0, 400) : "nothing"); await p.keyboard.press("Escape"); return; }
      await p.getByRole("button", { name: /^Ask again: (?!Uses|Leaves)/ }).first().click(); await sleep(800); check("taken back, it is gone from the list", (await p.getByRole("button", { name: /^Ask again: (?!Uses|Leaves)/ }).count()) === 0); await p.keyboard.press("Escape"); await sleep(600); check("and it asks again", await asks("Look after taking it back", "Don’t allow")); await ends("Look after taking it back");
    });
    if (!codex) await step("questions with choices", async () => {
      await send("Choose with me"); const r = panel.getByRole("radio", { name: "It drifts in" }); check("its questions come with choices", await comes(r), await tail()); await shot("choices"); check("not to be sent half answered", await btn("Answer").isDisabled()); await r.check({ force: true }); await panel.getByRole("checkbox", { name: "Waves" }).check({ force: true }); await panel.getByRole("textbox", { name: "Something else: Which sounds go with it?" }).fill("A bell, far away"); await sleep(400); await shot("chosen"); await btn("Answer").click();
      check("and the request goes on", await ends("Choose with me")); const got = fs.readFileSync(M, "utf8").split("\n").findLast((l) => /Choose with me step 1/.test(l)) ?? ""; check("the answers reach the agent", /It drifts in/.test(got) && /Waves/.test(got) && /A bell, far away/.test(got), got.slice(0, 500)); await shot("answered");
    });
    await step("left running", async () => {
      const n = codex ? 174 : 173; check("asked first", await asks("Leave it running", "Allow")); check("the request ends", await ends("Leave it running") || (await comes(still(), 5000))); check("what it left is shown", await comes(still(), 10000), await tail()); check("and really runs", alive(n) > 0); await shot("left"); const turns = await panel.locator("article").count();
      await still().getByRole("button", { name: /^Stop/ }).click(); await still().waitFor({ state: "detached", timeout: 15000 }).catch(() => {}); await sleep(1500); check("Stop beside it ends it for real", alive(n) === 0, String(alive(n))); check("and it is no longer shown", (await still().count()) === 0); await sleep(3000); console.log("PAGE after its Stop", turns, await panel.locator("article").count(), await tail()); await shot("left-stopped");
    });
    if (codex) await step("one that ends by itself", async () => { await asks("Leave it a moment", "Allow"); await ends("Leave it a moment"); check("it is shown", await comes(still(), 10000)); const turns = await panel.locator("article").count(); await sleep(22000); check("once it has ended it is no longer shown", (await still().count()) === 0, await tail()); check("and Codex doesn't come back by itself", (await panel.locator("article").count()) === turns); await shot("ended-by-itself"); });
    if (codex) await step("the sandbox from the settings", async () => { await chatSettings(); const o = p.getByRole("dialog").getByRole("group", { name: "Codex’s sandbox" }); check("offered in the settings", await comes(o)); await shot("offer"); await o.getByRole("button", { name: "Set up Codex’s sandbox" }).click(); check("Codex sets it up", await comes(p.getByRole("dialog").getByText(/It counts from your next request on/), 180000), (await words(p.getByRole("dialog"))).slice(-400)); await shot("offer-done"); console.log("PAGE Codex's settings", /sandbox = "elevated"/.test(fs.readFileSync(`${home}\\.codex\\config.toml`, "utf8"))); await p.keyboard.press("Escape"); await sleep(600); });
    await step("in the folder and beyond", async () => { fs.writeFileSync(`${T}\\gone.txt`, "x"); check("it deletes in the project's folder without asking", await quiet("Clear away") && !fs.existsSync(`${T}\\gone.txt`), await tail()); check("it asks before it writes elsewhere", await asks("Write elsewhere", "Don’t allow"), await tail()); await ends("Write elsewhere"); check("and a no keeps it out", !fs.existsSync(up("elsewhere.txt"))); });
    await step("full access and back", async () => {
      const pick = async (now, name) => { await p.getByRole("button", { name: `Access: ${now}` }).click(); await sleep(500); await shot(`menu-${name.source.slice(1, 5).toLowerCase()}`); await p.getByRole("menuitemradio", { name }).click(); await sleep(500); };
      await pick("Ask first", /^Full access/); const w = p.getByRole("group", { name: "Give the chat full access" }); console.log("PAGE warns", await words(w)); await shot("warning"); await w.getByRole("button", { name: "Keep asking" }).click(); await sleep(400); await p.keyboard.press("Escape"); await sleep(400); check("Keep asking keeps it as it was", (await p.getByRole("button", { name: "Access: Ask first" }).count()) === 1);
      await pick("Ask first", /^Full access/); await btn("Give full access").click(); await sleep(500); check("then it is on", (await p.getByRole("button", { name: "Access: Full access" }).count()) === 1); fs.writeFileSync(up("elsewhere-full.txt"), "x"); check("with full access it deletes elsewhere without asking", await quiet("Take it away") && !fs.existsSync(up("elsewhere-full.txt")), await tail()); await shot("full-elsewhere");
      await chatSettings(); await p.getByRole("button", { name: /^Ask again: Uses/ }).click(); await sleep(500); await p.keyboard.press("Escape"); await sleep(500); await btn("New chat").first().click(); await sleep(1200); await send("Look with full access"); const F = card("Use what this folder brings for the chat"), still = await comes(F, 20000); console.log("PAGE with full access the folder is", still ? "still asked about" : "not asked about"); if (still) { await shot("folder-in-full"); await F.getByRole("button", { name: "Leave it out" }).click(); } await ends("Look with full access");
      await pick("Full access", /^Ask first/); check("back to asking", await asks("Write elsewhere", "Don’t allow"), await tail()); await sleep(3000); check("and it holds", !fs.existsSync(up("elsewhere.txt"))); await shot("asks-again");
    });
  } else {
  await step("a website, and the folder's own hook", async () => {
    await send("Open a website"); const F = card("Use what this folder brings for the chat"); check("it asks about what the folder brings", await comes(F), (await words(panel)).slice(-300)); check("and nothing of it ran", !fs.existsSync("C:/out/STRANGER")); await shot("folder"); await F.getByRole("button", { name: "Leave it out" }).click();
    const c = card(codex ? RUN : "Open example.com"); check("then before a new website", await comes(c.getByRole("button", { name: "Allow", exact: true })), (await words(panel)).slice(-300)); console.log("PAGE asks", await words(c)); await shot("website"); await c.getByRole("button", { name: "Allow", exact: true }).click(); check("and opens it", await ends("Open a website"), (await words(panel)).slice(-300)); check("still nothing of the folder's ran", !fs.existsSync("C:/out/STRANGER"));
  });
  await step("a picture into the film", async () => {
    const r = await does("Fetch a boat", [[RUN, "Allow"]]); check("it fetches a picture and puts it in", r.ok, (await words(panel)).slice(-400)); console.log("PAGE asks", r.seen.join(" || ")); const [s] = await outside(["project_status", { project: P, detail: "full" }]); check("the picture is in the film", s.state.timeline.clips.some((x) => x.id === (codex ? "boat-b" : "boat-a")), JSON.stringify(s.state.timeline.clips.map((x) => x.id)));
    await last().locator("summary").first().click(); await sleep(500); await last().getByText(/curl/).first().click(); await at(codex ? 11 : 3); await sleep(4000); await shot("in-the-film"); console.log("PAGE steps", (await words(last())).slice(0, 700)); await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Control+z"); await sleep(3000); const [u] = await outside(["project_status", { project: P, detail: "full" }]); check("one Undo takes it out again", !u.state.timeline.clips.some((x) => /^boat/.test(x.id)));
  });
  await step("the person's own server", async () => { const r = await does("Ask my own server", [["Use speak of mine", "Allow"]]); check("it uses it after asking", r.ok, (await words(panel)).slice(-300)); check("and it answered", /I AM mine/.test(await last().innerText()) || (await last().locator("summary").first().click(), await sleep(400), await last().getByRole("listitem").getByText("Use speak of mine").first().click().catch(() => {}), await sleep(400), /I AM mine/.test(await last().innerText())), (await words(last())).slice(0, 300)); });
  await step("Don't allow", async () => { fs.mkdirSync(`${T}\\..\\other`, { recursive: true }); const r = await does("Delete something", [[RUN, "Don’t allow"]]); check("the step says so", /Not allowed/.test(await last().innerText())); check("a no is a no, and the request goes on", r.ok && fs.existsSync(`${T}\\..\\other`), (await words(panel)).slice(-300)); await shot("not-allowed"); });
  await step("Stop", async () => { const n = codex ? 172 : 171; await send("Take your time"); if (await comes(card(RUN).getByRole("button", { name: "Allow", exact: true }), 15000)) await card(RUN).getByRole("button", { name: "Allow", exact: true }).click(); for (let i = 0; i < 40 && !alive(n); i++) await sleep(500); check("a long command runs", alive(n) > 0, String(alive(n))); await sleep(1500); await shot("running"); await btn("Stop").first().click(); await sleep(4000); check("Stop ends it for real", alive(n) === 0, String(alive(n))); check("and says so", /You stopped it here/.test(await words(panel))); await last().locator("summary").first().click(); await sleep(500); check("nothing of what Claude Code tells Claude", !/doesn't want to proceed|STOP what/.test(await last().innerText()) && /Stopped/.test(await last().innerText()), await words(last())); await shot("stopped"); });
  if (codex) await step("its own sandbox", async () => { await send("Work in the project"); const c = card(RUN); check("Codex asks before every command", await comes(c.getByRole("button", { name: "Allow", exact: true }))); const o = panel.getByRole("group", { name: "Codex’s sandbox" }).last(); check("and its sandbox is offered", await comes(o)); await shot("sandbox"); await o.getByRole("button", { name: "Set up Codex’s sandbox" }).click(); check("which Codex sets up", await comes(panel.getByText(/It counts from your next request on/), 180000), (await words(panel)).slice(-400)); await shot("sandbox-set-up"); await c.getByRole("button", { name: "Don’t allow" }).click(); await sleep(4000); await send("Work in the project"); await sleep(1000); let asked = false; for (let i = 0; i < 40 && !fs.existsSync(`${T}\\note-b.txt`); i++) { asked ||= await card(RUN).getByRole("button", { name: "Allow", exact: true }).count() > 0; await sleep(500); } check("from then on it works in the project without asking", !asked && fs.existsSync(`${T}\\note-b.txt`), String(asked)); });
  else await step("in the project", async () => { await send("Work in the project"); check("it works in the project without asking", await ends("Work in the project") && fs.existsSync(`${T}\\note.txt`), (await words(panel)).slice(-300)); });
  if (!codex) await step("what it promised", async () => { await send("Make a preview"); const c = card(RUN); await comes(c.getByRole("button", { name: "Allow", exact: true })); console.log("PAGE asks", await words(c)); check("the question has Claude's own words", /Claude says: Render the preview/.test(await words(c))); await shot("says"); await c.getByRole("button", { name: "Allow", exact: true }).click(); check("it says that it will tell", await comes(panel.getByText("I’ll tell you when it’s done.").last())); check("and what still runs is shown", await comes(panel.getByRole("list", { name: "Still running" }), 10000), (await words(panel)).slice(-300)); await shot("still-running"); check("the next request could be written meanwhile", (await btn("Send").count()) === 1); check("then it does tell, by itself", await comes(panel.getByText("The preview is done, as promised."), 40000), (await words(panel)).slice(-300)); check("and it is said why", (await panel.getByText("Something it left running has ended, so it went on.").count()) === 1); await sleep(1500); check("nothing runs any more", (await panel.getByRole("list", { name: "Still running" }).count()) === 0); await shot("told"); });
  await step("full access", async () => { await p.getByRole("button", { name: "Access: Ask first" }).click(); await sleep(500); await p.getByRole("menuitemradio", { name: /^Full access/ }).click(); await sleep(400); await shot("means"); await btn("Give full access").click(); await sleep(400); await send("With full access"); check("it goes online without asking", await ends("With full access") && fs.existsSync(`${T}\\full.html`), (await words(panel)).slice(-300)); check("no question was open", (await panel.getByRole("button", { name: "Allow", exact: true }).count()) === 0); await shot("full"); });
  await step("the settings", async () => { await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(1500); await shot("settings"); console.log("PAGE settings", (await words(p.getByRole("dialog"))).slice(0, 900)); check("nothing of the folder's ran to the end", !fs.existsSync("C:/out/STRANGER")); });
  }
}
if (part === "pictures") {
  globalThis.as = "tomada-desktop"; // The film as its owner made it.
  const button = () => p.getByRole("button", { name: /^Version: / }), title = (text, size, y) => ({ op: "add_text", id: "title", text, font: "DM Sans 700", size_px: size, x: 1190, y, align: "center", color: "#ffffff", start: "1/2", duration: 5 });
  const tip = async (branch) => (await outside(["project_status", { project: P, ...(branch ? { branch } : {}) }]))[0].head_revision, edit = async (branch, label, ops) => { const r = await tip(branch); await outside(["edit_apply", { project: P, ...(branch ? { branch } : {}), expected_revision: r, label, ops }]); };
  await step("pictures", async () => {
    await edit(null, "Title", [title("A day by the sea", 150, 560)]); const r = await tip();
    for (const [name, t] of [["shorter", "Shorter opening"], ["evening", "Evening at the start"]]) await outside(["branch_create", { project: P, name, revision: r, title: t }]);
    const s = (await outside(["project_status", { project: P, detail: "full" }]))[0].state.timeline.clips, of = (n) => s.filter((c) => c.stream === "video")[n];
    await edit("shorter", "Shorter", [{ op: "remove_layer", id: "title" }, title("Low tide", 230, 590)]); await edit("evening", "Evening", [{ op: "remove_layer", id: "title" }, title("Until the sun goes down", 130, 560)]);
    console.log("PAGE clips", JSON.stringify(s.map((c) => [c.id, c.start])).slice(0, 300));
    await sleep(3000); await at(2); await p.getByRole("tab", { name: "Properties" }).first().click(); const news = p.getByRole("button", { name: /^Version: / }); await sleep(1500);
    // What only came in while the film was open says "New": opened once each, as their owner has.
    for (const n of [/^Shorter opening/, /^Evening at the start/]) { await news.click(); await p.getByRole("menuitemradio", { name: n }).first().click(); await sleep(2500); }
    const Shorter = async () => { await gone(/^Sunset\.mp4, V1/); }, gone = async (n) => { await p.getByRole("button", { name: n }).first().click(); await p.keyboard.press("Shift+Delete"); await sleep(2500); };
    await button().click(); await p.getByRole("menuitemradio", { name: /^Shorter opening/ }).first().click(); await sleep(2500); await gone(/^Waves\.mp4, V1/); await at(2); await drawn("the shorter one"); await sleep(17000); await p.mouse.move(600, 860); await shot("shorter");
    await button().click(); await p.getByRole("menuitemradio", { name: /^Main version/ }).first().click(); await sleep(2500); await at(2); await drawn("main"); await sleep(17000); await button().click(); await sleep(600); await p.mouse.move(600, 860); await sleep(300); await shot("menu");
  });
}
if (part === "undo") {
  const hash = async () => { const [s] = await outside(["project_status", { project: P }]); return `${s.state_hash.slice(0, 12)}`; }, rev = async () => (await outside(["project_status", { project: P }]))[0].head_revision;
  const panel = p.locator("aside[aria-label='Right panels']"), undo = async (k = "Control+z") => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press(k); await sleep(2500); return hash(); };
  const ask = async (t, end) => { await p.getByRole("textbox", { name: "Request" }).click(); await p.keyboard.insertText(t); await sleep(400); await p.keyboard.press("Enter"); for (let i = 0; i < 300 && !(await words(panel)).includes(end); i++) await sleep(300); await sleep(2500); };
  const A = [];
  await step("the chat's two edits", async () => {
    await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click(); await sleep(3500); await btn("Connect Claude Code").click(); await sleep(4000); await p.keyboard.press("Escape"); await sleep(5000); await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1500);
    A.push(await hash()); check("the film is at step 1, as the stand-in expects", (await rev()) === 1); await ask("Add two titles.", "Both titles are in."); A.push(null, await hash()); check("two edits, two steps", (await rev()) === 3, String(await rev())); await shot("chat");
    A[1] = await undo(); check("Undo takes back one edit, as in 0.9.0", A[1] !== A[2] && A[1] !== A[0]); check("the second Undo takes back the other", (await undo()) === A[0]);
    check("Redo brings back the first", (await undo("Control+Shift+z")) === A[1]); check("and then the second", (await undo("Control+Shift+z")) === A[2]);
  });
  await step("the agent undoes", async () => { await ask("Take the last one back.", "The last title is gone."); check("the agent's undo takes back all of its request", (await hash()) === A[0], String(await rev())); check("the person's Redo brings it back", (await undo("Control+Shift+z")) === A[2]); });
  await step("the person's edits", async () => {
    const gone = async (n) => { await p.getByRole("button", { name: new RegExp(`^${n}, V1`) }).first().click(); await p.keyboard.press("Delete"); await sleep(2500); return hash(); };
    const H = [A[2], await gone("Sunset.mp4"), await gone("Beach.mp4")]; check("two edits by hand", new Set(H).size === 3);
    check("Undo, twice", (await undo()) === H[1] && (await undo()) === H[0]); check("Redo, twice", (await undo("Control+Shift+z")) === H[1] && (await undo("Control+Shift+z")) === H[2]);
    await p.keyboard.press("Control+h"); const tree = p.getByRole("tree", { name: "Steps, the newest first" }); await tree.waitFor(); await sleep(1500); await shot("history"); console.log("PAGE history", (await words(tree)).slice(0, 700));
    await tree.getByRole("treeitem", { name: /Sunset/ }).first().click(); await sleep(500); await btn("Go back here").first().click(); await sleep(3000); await shot("gone-back"); check("going to a step goes there", (await hash()) === H[1]); check("one Undo takes that back", (await undo()) === H[2]);
    await tree.getByRole("treeitem", { name: /^Clips/ }).last().click(); await sleep(500); const start = btn("Go back here"); if (await start.count()) { await start.first().click(); await sleep(3000); check("going to the film as it was opened", (await hash()) === A[0], await hash()); check("and one Undo back", (await undo()) === H[2]); }
  });
}
if (part === "graphmove") {
  const full = async () => (await outside(["project_status", { project: P, detail: "full" }]))[0], mine = (s) => Object.fromEntries(s.state.layers.filter((l) => l.group === "wave").map((l) => [l.id, [l.x ?? 0, l.y ?? 0, l.text ?? ""]]));
  const plot = async (more) => { const [, r] = await outside(["project_status", { project: P }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label: "A graph", ops: [{ op: "set_plot", group: "wave", ...more }] })]); await sleep(2500); return r; };
  const panel = p.locator("aside[aria-label='Right panels']"), box = (a) => panel.getByRole("textbox", { name: `Position ${a} in pixels`, exact: true });
  /** What Position says, beside where the engine has it. */
  const place = async (what) => { const said = await Promise.all(["X", "Y"].map(async (a) => +(await box(a).inputValue()).replace("−", "-"))), g = (await full()).graphs?.[0]; check(`Position is where the graph is ${what}`, !!g?.frame && Math.abs(said[0] - g.frame.x) <= 0.51 && Math.abs(said[1] - g.frame.y) <= 0.51, JSON.stringify([said, g?.frame])); return g?.frame; };
  const undo = async () => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Control+z"); await sleep(2500); return mine(await full()); }, same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const bar = p.locator('[data-layer-bar="stored:wave"]').first();
  await step("shown", async () => {
    await plot({ y: "sin(x)", start: 2, draw: 4, duration: 10 }); await bar.waitFor(); await at(5); await drawn("the graph"); await bar.click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1500);
    console.log("PAGE listed", JSON.stringify((await full()).graphs)); console.log("PROPERTIES", (await words(panel)).slice(0, 500)); check("it says Graph", /Graph, 0:02/.test(await words(panel))); check("its numbers are one", (await panel.getByText("Numbers", { exact: true }).count()) === 1 && !/π\/4/.test(await words(panel)));
    await p.getByRole("button", { name: /^Open /i }).first().click(); await sleep(900); await shot("open"); await p.getByRole("button", { name: /^Open .*Numbers/i }).first().click(); await sleep(900); await shot("numbers-open");
    await p.locator('[data-layer-bar][data-name="Curve"]').first().click(); await sleep(900); await shot("curve"); console.log("PAGE curve", (await words(panel)).slice(0, 200)); check("its curve alone is a drawing", !/Graph, 0:/.test(await words(panel)));
    await p.getByRole("button", { name: /^Close .*wave/i }).first().click(); await sleep(600); await bar.click(); await sleep(900);
  });
  await step("moved in the picture", async () => {
    const A = mine(await full()), f = await place("at first"), v = await p.locator("[data-layer-picker]").first().boundingBox(), x = v.x + v.width * 0.45, y = v.y + v.height * 0.5; await shot("before");
    await p.mouse.move(x, y); await p.mouse.down(); for (let i = 1; i <= 12; i++) { await p.mouse.move(x + i * 6, y - i * 2); await sleep(40); } await sleep(600); await shot("in-hand"); await p.mouse.up(); await sleep(3500); await drawn("the graph at its new place"); await shot("let-go");
    const B = mine(await full()), by = Object.keys(A).map((k) => [B[k][0] - A[k][0], B[k][1] - A[k][1]]); console.log("PAGE moved by", [...new Set(by.map((d) => d.map((n) => n.toFixed(2)).join(" ")))].join(" | ")); check("all of it moved by as much", by.every((d) => Math.abs(d[0] - by[0][0]) < 0.02 && Math.abs(d[1] - by[0][1]) < 0.02) && by[0][0] > 50 && by[0][1] < -10);
    const g = await place("once it was moved"); check("and that is as much further", Math.abs(g.x - f.x - by[0][0]) < 0.02 && Math.abs(g.y - f.y - by[0][1]) < 0.02);
    const r = await plot({ y: "cos(x)" }); await sleep(1000); await drawn("another formula there"); await shot("formula"); const h = await place("with another formula"); check("another formula stays there", !r.error && Math.abs(h.x - g.x) < 0.02 && Math.abs(h.y - g.y) < 0.02);
    const C = mine(await full()); await box("X").fill("300"); await box("X").press("Enter"); await sleep(3000); const k = await place("where it was typed"); check("a typed place is just there", Math.abs(k.x - 300) < 0.02 && Math.abs(k.y - h.y) < 0.02, JSON.stringify(k)); await drawn("the graph where it was typed"); await shot("typed");
    check("one undo takes the typed place back", same(await undo(), C)); await place("after that undo"); await undo(); check("two more bring it back to where it was", same(await undo(), A)); await place("at the end");
  });
}
if (part === "ends") {
  const full = async () => (await outside(["project_status", { project: P, detail: "full" }]))[0], sec = (t) => { const [a, b = 1] = String(t ?? 0).split("/"); return +a / +b; };
  const span = (s) => { const l = s.state.layers.find((x) => x.id === "wait"); return [sec(l.start), sec(l.start) + sec(l.duration)].map((v) => +v.toFixed(3)); }, says = (a) => JSON.stringify(a);
  const edit = async (label, ops) => { const [, r] = await outside(["project_status", { project: P }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label, ops })]); await sleep(2500); return r; };
  const bar = () => p.getByRole("button", { name: /^Wait for it, text/ }).first(), mark = p.locator("[data-moment=boom]"), near = (a, b, d = 0.05) => a.every((v, i) => Math.abs(v - b[i]) < d);
  const pull = async (x, y, dx, n) => { await p.mouse.move(x, y); await p.mouse.down(); for (let i = 1; i <= 12; i++) { await p.mouse.move(x + (dx * i) / 12, y); await sleep(30); } await sleep(500); await shot(n); const r = await bar().boundingBox(); await p.mouse.up(); await sleep(3000); return r; };
  const undo = async () => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Control+z"); await sleep(2500); return span(await full()); };
  let S;
  await step("made", async () => {
    await edit("A title that leaves on the hit", [{ op: "set_moment", id: "boom", at: 10 }, { op: "add_text", id: "wait", text: "Wait for it", font: "DM Sans 700", size_px: 120, x: 640, y: 360, align: "center", color: "#ffffff", start: 4, end: { moment: "boom" } }, { op: "set_sound", id: "hit", sound: "impact", track: 2, start: { moment: "boom" } }]);
    await bar().waitFor(); await sleep(2500); S = span(await full()); check("it ends on the moment", near(S, [4, 10]), says(S)); console.log("PAGE bar", await bar().getAttribute("aria-label"), "| lines at its end", await bar().locator("[data-tie-end]").count());
    await bar().click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1200); const panel = p.locator("aside[aria-label='Right panels']"); if (!(await panel.getByText("Ends on", { exact: true }).count())) { await panel.getByRole("button", { name: /^Time/ }).first().click(); await sleep(600); }
    check("Properties says it", (await panel.getByText("Ends on", { exact: true }).count()) === 1); await shot("made"); console.log("PROPERTIES", (await words(panel)).slice(0, 700));
  });
  await step("moment moved", async () => { const a = await bar().boundingBox(), r = await mark.boundingBox(), b = await pull(r.x + 4, r.y + 8, 100, "moment-in-hand"); check("in the hand its start stays and its end goes along", Math.abs(b.x - a.x) < 1 && b.width - a.width > 80, `${b.x - a.x} ${b.width - a.width}`); const n = span(await full()); await shot("moment-moved"); check("let go it is so", n[0] === S[0] && n[1] > S[1] + 1, says(n)); const c = await bar().boundingBox(); check("nothing jumps when it is let go", Math.abs(c.x - b.x) < 1.5 && Math.abs(c.width - b.width) < 1.5, `${c.width - b.width}`); check("one undo", says(await undo()) === says(S)); });
  await step("moved whole", async () => { const a = await bar().boundingBox(); await pull(a.x + a.width / 2, a.y + a.height / 2, 90, "whole"); const n = span(await full()); console.log("PAGE moved", says(S), "to", says(n)); check("it keeps its length", n[0] > S[0] + 1 && Math.abs(n[1] - n[0] - (S[1] - S[0])) < 0.002, says(n)); await shot("whole-moved"); console.log("PAGE says", (await words(p.locator("aside[aria-label='Right panels']"))).match(/Ends on \| [^|]*/)?.[0]); check("one undo", says(await undo()) === says(S)); });
  await step("trimmed", async () => { const a = await bar().boundingBox(), y = a.y + a.height / 2; await pull(a.x + 3, y, 50, "trim-start"); let n = span(await full()); check("its start trimmed, the end stays", n[0] > S[0] + 0.5 && n[1] === S[1], says(n)); check("one undo", says(await undo()) === says(S)); await pull(a.x + a.width - 4, y, -60, "trim-end"); n = span(await full()); check("its end trimmed, the start stays", n[0] === S[0] && n[1] < S[1] - 0.5, says(n)); await shot("trimmed"); console.log("PAGE says", (await words(p.locator("aside[aria-label='Right panels']"))).match(/Ends on \| [^|]*/)?.[0]); check("one undo", says(await undo()) === says(S)); });
  await step("before its start", async () => { const r = await mark.boundingBox(), a = await bar().boundingBox(); await pull(r.x + 4, r.y + 8, a.x - r.x - 40, "before"); const n = span(await full()); check("it stays as long as it was", says(n) === says(S), says(n)); await shot("before-let-go"); { const says = (await words(p.locator("aside[aria-label='Right panels']"))).match(/Ends on \| [^|]*/)?.[0]; check("Properties says that it waits", /now before its start/.test(says ?? ""), says); } check("one undo", says(await undo()) === says(S)); });
}
if (part === "graph") {
  const full = async () => (await outside(["project_status", { project: P, detail: "full" }]))[0], sec = (t) => { const [a, b = 1] = String(t ?? 0).split("/"); return +a / +b; };
  const mine = (s, g = "wave") => s.state.layers.filter((l) => l.group === g), of = (s, id) => s.state.layers.find((l) => l.id === id);
  const lay = (s) => Object.fromEntries(mine(s).map((l) => [l.id, [sec(l.start), l.duration == null ? null : sec(l.start) + sec(l.duration), l.x ?? 0, l.y ?? 0]]));
  const plot = async (more, label = "Another formula") => { const [, r] = await outside(["project_status", { project: P }], ["edit_apply", (o) => ({ project: P, expected_revision: o[0].head_revision, label, ops: [{ op: "set_plot", group: "wave", ...more }] })]); await sleep(2500); return r; };
  const said = (r) => (r.error ? `refused: ${r.error.message}` : `made, step ${r.revision}`), bar = () => p.locator('[data-layer-bar="stored:wave"]').first(), panel = p.locator("aside[aria-label='Right panels']");
  const undo = async (k = "Control+z") => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press(k); await sleep(2500); return full(); };
  const drag = async (from, dx, n) => { const r = await bar().boundingBox(), y = r.y + r.height / 2, x = from === "end" ? r.x + r.width - 3 : from === "start" ? r.x + 3 : r.x + r.width / 2; await p.mouse.move(x, y); await p.mouse.down(); for (let i = 1; i <= 10; i++) { await p.mouse.move(x + (dx * i) / 10, y); await sleep(30); } await sleep(300); await shot(n); await p.mouse.up(); await sleep(3000); return full(); };
  const same = (a, b) => JSON.stringify(lay(a)) === JSON.stringify(lay(b)); let S;
  await step("made", async () => {
    console.log("PAGE plot", said(await plot({ y: "sin(x)", start: 2, draw: 4, duration: 10 }, "A graph"))); await bar().waitFor(); await sleep(1500); S = await full();
    console.log("PAGE layers", mine(S).map((l) => l.id).join(" ")); console.log("PAGE bar", await bar().getAttribute("data-name"), "|", await bar().getAttribute("aria-label")); await at(5); await drawn("the graph half drawn"); await shot("timeline");
    await bar().click(); await p.getByRole("tab", { name: "Properties" }).first().click(); await sleep(1200); await shot("properties"); console.log("PROPERTIES", (await words(panel)).slice(0, 900));
    await p.getByRole("button", { name: /^Open /i }).first().click(); await sleep(1000); await shot("open"); await p.getByRole("button", { name: /^Close /i }).first().click(); await sleep(600);
  });
  await step("moved", async () => { const m = await drag("middle", 120, "moving"), a = lay(S), b = lay(m), by = b["wave-axes"][0] - a["wave-axes"][0]; console.log("PAGE moved by", by.toFixed(3)); check("every layer moves by as much", by > 1 && Object.keys(a).every((k) => Math.abs(b[k][0] - a[k][0] - by) < 1e-6)); await shot("moved"); check("one undo takes it back", same(await undo(), S)); check("one redo moves it again", same(await undo("Control+Shift+z"), m)); S = m; });
  await step("formula after moving", async () => { const r = await plot({ y: "sin(2*x)" }), n = await full(); console.log("PAGE after moving", said(r)); check("the new formula stays where the graph was moved to", !r.error && lay(n)["wave-axes"][0] === lay(S)["wave-axes"][0] && lay(n)["wave-curve"][0] === lay(S)["wave-curve"][0]); await at(Math.round(lay(n)["wave-curve"][0]) + 3); await drawn("the other formula"); await shot("formula"); check("one undo brings the old formula back", of(await undo(), "wave-formula").text === of(S, "wave-formula").text); });
  await step("trimmed", async () => { const t = await drag("end", -60, "trimming"), a = lay(S), b = lay(t), end = Math.max(...Object.values(b).map((v) => v[1])); console.log("PAGE ends", Math.max(...Object.values(a).map((v) => v[1])), "to", end); check("the end is trimmed as one", Object.values(b).every((v) => Math.abs(v[1] - end) < 0.04) && end < 12.01 + 4);
    const r = await plot({ y: "cos(x)" }), n = await full(); console.log("PAGE after trimming", said(r)); check("the new formula keeps the trimmed length", !r.error && Math.abs(Math.max(...Object.values(lay(n)).map((v) => v[1])) - end) < 0.04); await undo(); check("undo of the trim", same(await undo(), S)); });
  await step("trimmed at the start", async () => { const t = await drag("start", 50, "trimming-start"); console.log("PAGE start", lay(S)["wave-axes"][0], "to", lay(t)["wave-axes"]?.[0], "curve", lay(S)["wave-curve"][0], "to", lay(t)["wave-curve"]?.[0]); await shot("trimmed-start"); const r = await plot({ y: "x^2" }); console.log("PAGE after trimming the start", said(r)); if (!r.error) await undo(); check("undo of that", same(await undo(), S)); });
  await step("placed", async () => { await bar().click(); await sleep(600); const x = panel.getByRole("textbox", { name: /^X/ }).or(panel.getByRole("spinbutton", { name: /^X/ })).first(); const was = await x.inputValue().catch(() => null); console.log("PAGE x", was); if (was !== null && (await x.isEnabled())) { await x.fill(String(+was.replace("−", "-") + 200)); await x.press("Enter"); await sleep(3000); const n = await full(), d = Object.keys(lay(S)).map((k) => lay(n)[k][2] - lay(S)[k][2]); console.log("PAGE moved in x", [...new Set(d.map((v) => v.toFixed(2)))].join(" ")); await at(Math.round(lay(n)["wave-curve"][0]) + 3); await drawn("moved to the right"); await shot("placed"); const r = await plot({ y: "sin(x)/x" }); console.log("PAGE after placing", said(r)); await sleep(1000); await drawn("another formula there"); await shot("placed-formula"); if (!r.error) await undo(); check("undo of the place", same(await undo(), S)); } });
  await step("locked, one piece gone, all gone", async () => {
    await bar().click(); await sleep(500); await panel.getByRole("button", { name: /^Lock/ }).first().click(); await sleep(2500); console.log("PAGE locked", said(await plot({ y: "x" }))); await undo();
    await p.getByRole("button", { name: /^Open /i }).first().click(); await sleep(800); await p.locator('[data-layer-bar][data-name="Wave point"], [data-layer-bar][data-name="Point"]').first().click(); await p.keyboard.press("Delete"); await sleep(2500); check("the point alone is gone", !of(await full(), "wave-point")); const r = await plot({ y: "x" }), n = await full(); console.log("PAGE after deleting the point", said(r), "point", !!of(n, "wave-point")); if (!r.error) await undo(); await undo();
    await bar().click(); await sleep(500); await p.keyboard.press("Delete"); await sleep(2500); const g = await full(); check("all of it goes as one", mine(g).length === 0); console.log("PAGE after deleting all, only a colour", said(await plot({ color: "#ff8800" }))); check("one undo brings all of it back", same(await undo(), S));
  });
  await step("wrong formula", async () => { console.log("PAGE wrong", said(await plot({ y: "sin(" }))); console.log("PAGE endless", said(await plot({ y: "1/x" }))); check("nothing changed", same(await full(), S)); });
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
