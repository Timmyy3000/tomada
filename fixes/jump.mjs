// jump.mjs <old|new>: jumps to and fro between two 3D scenes in the installed app: until the new picture is there the old one stays, and it is never black or empty.
import { createRequire } from "node:module"; import fs from "node:fs"; import { execFileSync, spawn, spawnSync } from "node:child_process"; import { createHash } from "node:crypto";
const { chromium } = createRequire("C:/in/x.js")("playwright-core"), who = process.argv[2], isNew = who === "new", A = process.env.LOCALAPPDATA + "\\Tomada", T = process.env.USERPROFILE + "\\Documents\\Tomada\\swap", sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0; const say = (...a) => console.log("     ", ...a), check = (what, ok, more = "") => { if (!ok && isNew) bad++; console.log(ok ? "good " : isNew ? "WRONG" : "before", what, "-", String(more).slice(0, 420)); return ok; };
fs.mkdirSync(T, { recursive: true });
const engine = async () => {
  const e = spawn(A + "\\tomada-mcp.exe", ["--no-app", "--root", T], { stdio: ["pipe", "pipe", "ignore"], env: { ...process.env, TOMADA_HOME: "C:\\other-home" }, windowsHide: true }); let k = 0, buf = ""; const asked = new Map();
  e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); asked.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); }); await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "trial", version: "1" } });
  return { call: async (name, project, a = {}) => { const r = (await rpc("tools/call", { name, arguments: { ...a, project } })).result, s = r.structuredContent ?? JSON.parse(r.content[0].text); if (r.isError) throw new Error(`${name}: ${JSON.stringify(s).slice(0, 400)}`); return s; }, end: () => new Promise((ok) => { e.on("exit", ok); e.stdin.end(); }) };
};
const COLOR = { Old: "#d02020", New: "#20b040", Second: "#2050e0", Third: "#e0c020" };
const film = async (file, title) => const at = (id, start, fill) => [{ op: "add_vector", id: id + "-back", path: "M0 0H1280V720H0Z", fill, start, duration: 10 }, { op: "set_scene", layer: id, scene: { camera: { eye: [0, 1.1, 5.6], at: [0, 0.8, 0], fov: 28 }, ground: { kind: "shadow" }, parts: people } }, { op: "set_layer", layer: id, start, duration: 10 }];
{ const e = await engine(); await e.call("project_create", "film.toma", { width: 1280, height: 720, frame_rate: "24" }); await e.call("edit_apply", "film.toma", { expected_revision: 0, ops: [...at("one", 0, "#b050b0"), ...at("two", 10, "#30a060")] }); await e.end(); }
/** What the upper part of the picture shows, where only the background is. */
const seen = async (n) => { const r = execFileSync(A + "\\ffmpeg.exe", ["-v", "error", "-i", await stage(n), "-vf", "crop=iw*0.8:ih*0.1:iw*0.1:ih*0.3,scale=8:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]), m = [0, 1, 2].map((c) => { let t = 0; for (let k = c; k < r.length; k += 3) t += r[k]; return t / (r.length / 3); }); return m[0] > m[1] + 40 && m[2] > m[1] + 40 ? "one" : m[1] > m[0] + 40 && m[1] > m[2] + 30 ? "two" : `(${m.map(Math.round)})`; };
await step("to and fro", async () => {
  spawn(A + "\\tomada-desktop.exe", [T + "\\film.toma"], { detached: true, stdio: "ignore" }).unref(); p = await attach(/^(?!.*preview\.html)/); await p.locator("[data-layers]").first().waitFor({ timeout: 60000 }); await sleep(8000);
  const head = p.locator('[role=slider][aria-label="Playhead"]'); await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < 4; i++) await p.keyboard.press("PageUp"); await until(async () => (await seen("start")) === "one", 30000); check("the first scene is there", (await seen("start")) === "one", await seen("start")); await sleep(3000);
  let all = [], waits = [];
  for (let turn = 0; turn < 8; turn++) { const from = turn % 2 ? "two" : "one", to = turn % 2 ? "one" : "two", t = Date.now(), way = []; await head.focus(); await p.keyboard.press(turn % 2 ? "Home" : "End"); for (let i = 0; i < 2; i++) await p.keyboard.press(turn % 2 ? "PageUp" : "PageDown");
    let there = 0; while (Date.now() - t < 20000 && there < 3) { const s = await seen(`turn${turn}-${way.length % 40}`); way.push(s); if (s === to) there++; } waits.push(Date.now() - t); all.push(way.join(" ")); check(`${turn + 1}. from scene ${from} to ${to}: the old picture, then the new one, nothing else`, way.at(-1) === to && way.every((x) => x === from || x === to), `${way.length} looks: ${way.join(" ")}`); await sleep(1500); }
  say("ms until the new scene had been seen three times:", waits.join(" "));
});
console.log(bad, "failed"); process.exit(bad ? 1 : 0);
