// slot.mjs <part>: one part of the trial of the next Nightly, on a test build with an identity of its own. The same on the PC (unseen, SLOT_HIDDEN), in Windows Sandbox and on GitHub.
// SLOT_APP: the build's folder. SLOT_FILMS: films.py's folder. SLOT_OUT: pictures and results. Always muted; the sound is measured inside the page.
import { createRequire } from "node:module";
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
const { chromium } = createRequire(process.env.SLOT_PLAYWRIGHT ?? import.meta.url)("playwright-core");
const [part, ...args] = process.argv.slice(2);
const APP = process.env.SLOT_APP, FILMS = process.env.SLOT_FILMS, OUT = process.env.SLOT_OUT, PORT = Number(process.env.SLOT_PORT ?? 9451), ID = process.env.SLOT_ID ?? "dev.tomada.check";
const HERE = path.dirname(new URL(import.meta.url).pathname.replace(/^\/(\w:)/, "$1")), EXE = path.join(APP, "tomada-desktop.exe"), LOG = path.join(process.env.LOCALAPPDATA, ID, "logs", "tomada.log");
fs.mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), T0 = Date.now();
const say = (...a) => { const l = `${((Date.now() - T0) / 1000).toFixed(0).padStart(4)} s  ${a.join(" ")}`; console.log(l); fs.appendFileSync(path.join(OUT, "results.txt"), `${part}: ${l}\n`); };
let bad = 0;
const check = (what, ok, more = "") => { if (!ok) bad++; say(ok ? "good " : "WRONG", what, more); return ok; };
const win = (...a) => JSON.parse(execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(HERE, "win.ps1"), ...a.map((x) => (typeof x === "number" && x < 0 ? `m${-x}` : String(x)))], { encoding: "utf8", windowsHide: true, env: { ...process.env, SLOT_APP: APP } }).trim().split("\n").at(-1));
const film = (n) => path.join(FILMS, n);
const ENV = { ...process.env, TOMADA_HOME: path.join(OUT, "home"), WEBVIEW2_USER_DATA_FOLDER: path.join(OUT, "profile"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT} --mute-audio --autoplay-policy=no-user-gesture-required`, TOMADA_ADAPTER: process.env.SLOT_ADAPTER ?? "" };
if (!ENV.TOMADA_ADAPTER) delete ENV.TOMADA_ADAPTER;

let b, p, c, logAt = 0;
/** Every connection to the app's pages. While one is there, a page that nobody sees counts as seen. */
const links = [], reach = (url) => chromium.connectOverCDP(url).then((x) => (links.push(x), x)), letGo = () => Promise.all(links.splice(0).map((x) => x.close().catch(() => {})));
const logSize = () => (fs.existsSync(LOG) ? fs.statSync(LOG).size : 0);
const newLog = () => { const t = fs.existsSync(LOG) ? fs.readFileSync(LOG).subarray(logAt).toString("utf8").split("\n").filter(Boolean) : []; logAt = logSize(); return t; };
async function start(file, more = {}) {
  logAt = logSize();
  const env = { ...ENV, ...more }, H = process.env.SLOT_HIDDEN;
  if (H) spawn("python", [H, `"${EXE}"${file ? ` "${file}"` : ""}`, APP], { env, detached: true, stdio: "ignore", windowsHide: true }).unref();
  else spawn(EXE, file ? [file] : [], { env, detached: true, stdio: "ignore" }).unref();
  b = null;
  for (let i = 0; i < 150 && !b; i++) b = await reach(`http://127.0.0.1:${PORT}`).catch(() => sleep(400));
  if (!b) throw new Error("the app can't be reached");
  for (let i = 0; i < 100 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(300);
  c = await p.context().newCDPSession(p);
  p.setDefaultTimeout(15000);
  p.on("console", (m) => m.type() === "error" && say("   console:", m.text().slice(0, 240)));
  p.on("pageerror", (e) => { bad++; say("PAGE ERROR", e.message.slice(0, 200)); });
  if (file) await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 });
  await hook();
}
/** Each live picture as it is drawn, with the engine's own number of it; and every sound on its way out. */
const hook = () => p.evaluate(() => {
  if (window.__L) return;
  const L = (window.__L = { on: false, d: [], r: [], head: null }), G = WebGL2RenderingContext.prototype;
  for (const n of ["texSubImage2D", "texImage2D"]) { const f = G[n]; G[n] = function (...x) { const px = x[8]; if (px instanceof Uint8Array && px.byteOffset >= 64) { const v = new DataView(px.buffer, px.byteOffset - 64, 64); L.head = { q: v.getInt32(4, true), f: v.getInt32(8, true) }; } return f.apply(this, x); }; }
  const slider = () => document.querySelector('[role=slider][aria-label="Playhead"]'), head = () => +slider()?.getAttribute("aria-valuenow");
  const draw = G.drawArrays;
  G.drawArrays = function (...x) { const r = draw.apply(this, x); if (L.on && this.canvas.dataset.live !== undefined) L.d.push({ t: performance.now(), p: head(), ...L.head }); return r; };
  // Not by animation frames: a hidden page has none.
  setInterval(() => L.on && L.r.push([performance.now(), head()]), 15);
  // Every piece of the mix as the app places it, with when it starts and is stopped: the sound is put together again from these, so a busy page loses none.
  const S = (window.__S = { pieces: [], ctx: null }), B = AudioBufferSourceNode.prototype, start = B.start, stop = B.stop;
  B.start = function (at = 0, ...x) { S.ctx = this.context; S.pieces.push((this.__piece = { at: Math.max(at, this.context.currentTime), end: Infinity, data: this.buffer?.getChannelData(0), rate: this.buffer?.sampleRate, to: "" })); return start.call(this, at, ...x); };
  B.stop = function (at = 0) { if (this.__piece) this.__piece.end = Math.max(at, this.context.currentTime); return stop.call(this, at); };
});
/** A playhead still this long has stopped. GitHub's machines draw without a card and hold a page up by themselves. */
const SLOW = process.env.GITHUB_ACTIONS ? 220 : 100;
const wait = sleep, blur = () => p.evaluate(() => document.activeElement?.blur());
const text = async (l = p.locator("body")) => (await l.innerText()).replace(/\s*\n+\s*/g, " | ");
const shot = async (n) => fs.writeFileSync(path.join(OUT, `${part}-${n}.png`), Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
const go = async (sec, frames = 0) => { await p.locator('[role=slider][aria-label="Playhead"]').focus(); await p.keyboard.press("Home"); for (let i = 0; i < sec; i++) await p.keyboard.press("PageUp"); for (let i = 0; i < frames; i++) await p.keyboard.press("ArrowRight"); await blur(); };
const now = () => p.evaluate(() => +document.querySelector('[role=slider][aria-label="Playhead"]').getAttribute("aria-valuenow"));
const playing = () => p.getByRole("button", { name: /^Pause/ }).count();
const pause = async () => { if (await playing()) { await blur(); await p.keyboard.press("Space"); await wait(400); } };
const programs = () => win("left", APP).left;
async function setLive(on) {
  await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText("General", { exact: true }).first().click();
  const w = p.getByRole("switch", { name: "Live preview" }); await w.scrollIntoViewIfNeeded(); if ((await w.getAttribute("aria-checked")) !== String(on)) await w.click(); await wait(600); await p.keyboard.press("Escape"); await wait(2500);
}
async function close(everything = true) {
  await p.evaluate(() => void window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" }).catch(() => {})).catch(() => {});
  if (!everything) return;
  for (let i = 0; i < 40 && programs().length; i++) await sleep(500);
  check("nothing of Tomada is left running", !programs().length, programs().join(" "));
}
/** An agent outside: an engine of its own on the films' folder, and one edit of the film. */
async function outside(file, ...ops) {
  const e = spawn(path.join(APP, "tomada-mcp.exe"), ["--no-app", "--root", FILMS], { stdio: ["pipe", "pipe", "ignore"], env: { ...ENV, TOMADA_HOME: path.join(OUT, "home-outside") }, windowsHide: true });
  let k = 0, buf = ""; const asked = new Map();
  e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); asked.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
  const call = async (name, a) => { const r = (await rpc("tools/call", { name, arguments: { project: file, ...a } })).result; if (r.isError) throw new Error(`${name}: ${r.content[0].text.slice(0, 300)}`); return r.structuredContent ?? JSON.parse(r.content[0].text); };
  try {
    await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "outside", version: "1" } }); e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const s = await call("project_status", {}); if (!ops.length) return s;
    await call("edit_apply", { expected_revision: s.head_revision, ops }); return { at: Date.now(), head_revision: s.head_revision + 1 };
  } finally { e.kill(); }
}

/** What an engine outside says to one question of the film. */
async function says(file, name, a = {}) {
  const e = spawn(path.join(APP, "tomada-mcp.exe"), ["--no-app", "--root", FILMS], { stdio: ["pipe", "pipe", "ignore"], env: { ...ENV, TOMADA_HOME: path.join(OUT, "home-outside") }, windowsHide: true });
  let k = 0, buf = ""; const asked = new Map();
  e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); asked.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
  try {
    await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "outside", version: "1" } }); e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const r = (await rpc("tools/call", { name, arguments: { project: file, ...a } })).result; if (r.isError) throw new Error(`${name}: ${r.content[0].text.slice(0, 300)}`); return r.structuredContent ?? JSON.parse(r.content[0].text);
  } finally { e.kill(); }
}
/** From here on everything that goes to the speakers can be recorded: the app's sound graph is made anew, as when headphones are plugged in, and led past here. */
const tap = () => p.evaluate(async () => {
  const c = AudioNode.prototype.connect, T = (window.__T = {});
  AudioNode.prototype.connect = function (to, ...x) { const r = c.call(this, to, ...x); if (to instanceof AudioDestinationNode) { if (T.ctx !== this.context) Object.assign(T, { ctx: this.context, out: this.context.createMediaStreamDestination() }); c.call(this, T.out); } return r; };
  const M = navigator.mediaDevices, was = M.enumerateDevices.bind(M); M.enumerateDevices = async () => [...(await was()), { kind: "audiooutput", deviceId: "trial", groupId: "trial" }]; M.dispatchEvent(new Event("devicechange"));
});
/** Plays the film from its start for <sec> seconds and keeps what is heard, as 32-bit floats at 48,000 a second. */
async function record(name, sec, from = 0) {
  if (!(await p.evaluate(() => window.__T.out && window.__T.ctx.state !== "closed"))) { await go(0); await wait(2500); await p.keyboard.press("Space"); for (let i = 0; i < 40 && !(await p.evaluate(() => !!window.__T.out)); i++) await wait(100); await wait(1000); await pause(); }
  await go(from); await wait(from ? 1200 : 2500);
  await p.evaluate(() => { const T = window.__T; T.got = []; T.rec = new MediaRecorder(T.out.stream, { audioBitsPerSecond: 256000 }); T.rec.ondataavailable = (e) => T.got.push(e.data); T.rec.start(); });
  await p.keyboard.press("Space"); await wait(3000); const route = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route"); if (!from) await shot(name); await wait(sec * 1000 - 3000); const at = await now(); await pause();
  const n = await p.evaluate(async () => { const T = window.__T; await new Promise((ok) => { T.rec.onstop = ok; T.rec.stop(); }); const a = await new OfflineAudioContext(1, 48000, 48000).decodeAudioData(await new Blob(T.got).arrayBuffer()); T.pcm = a.getChannelData(0); return T.pcm.length; });
  const file = fs.openSync(path.join(OUT, `${name}.f32`), "w"); for (let i = 0; i < n; i += 480000) fs.writeSync(file, Buffer.from(await p.evaluate((i) => { const b = new Uint8Array(window.__T.pcm.slice(i, i + 480000).buffer); let s = ""; for (let k = 0; k < b.length; k += 32768) s += String.fromCharCode(...b.subarray(k, k + 32768)); return btoa(s); }, i), "base64")); fs.closeSync(file);
  say(`${name}: played ${sec} s (${route}), the playhead came to ${(at / 30).toFixed(1)} s, ${(n / 48000).toFixed(1)} s recorded`);
  return route;
}

/** Plays from <from> for <sec> seconds and says what somebody watching gets. `rest`: how long it stands there first. */
async function watch(name, fps, from, sec, rest) {
  await go(from); await wait(rest); newLog();
  const a = await now(); await p.evaluate(() => { Object.assign(window.__L, { on: true, d: [], r: [] }); }); await p.keyboard.press("Space"); await wait(sec * 1000);
  const { d, r, t1 } = await p.evaluate(() => { window.__L.on = false; return { d: window.__L.d, r: window.__L.r, t1: performance.now() }; });
  const route = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route"); await shot(name); await pause();
  const seconds = Array.from({ length: sec }, (_, i) => new Set(d.filter((x) => Math.floor((x.p - a) / fps) === i).map((x) => x.f)).size);
  const t0 = r[0][0], drawn = [t0, ...d.map((x) => x.t), t1], still = drawn.slice(1).map((t, i) => [Math.round(t - drawn[i]), +((d[i - 1]?.p ?? a) / fps).toFixed(1)]).sort((x, y) => y[0] - x[0]);
  const late = d.map((x) => ((x.p - x.f) * 1000) / fps).sort((x, y) => x - y), stands = []; let lastAt = t0, last = r[0][1];
  for (const [t, f] of r) if (f !== last) { if (t - lastAt > 100) stands.push([Math.round(t - lastAt), +(last / fps).toFixed(1)]); [last, lastAt] = [f, t]; }
  const at = (q) => Math.round(late[Math.min(late.length - 1, Math.floor(late.length * q))] ?? NaN), log = newLog();
  say(`${name}: SHOWN in each second from ${from} (of ${fps}): [${seconds.join(", ")}] | longest pause ${still[0][0]} ms at ${still[0][1]} s | late: half ${at(0.5)} ms, 95 % ${at(0.95)}, most ${at(1)}`);
  say(`   the clock, by the sound (${route}): ${last - a} of ${sec * fps} frames, stands over 100 ms: ${stands.length ? JSON.stringify(stands.slice(0, 8)) : "none"}`);
  for (const l of log.filter((l) => /steps aside|no frame for|without a frame|stood still|sound from|error|gpu_/.test(l)).slice(0, 14)) say("   log:", l.slice(11, 330));
  return { seconds, longest: still[0][0], stands };
}

/** The sound of the last <sec> seconds before now, of two pure tones: whatever they aren't is a click, and any silence is a gap. */
const heard = (tones, sec) => p.evaluate(([tones, sec]) => {
  const { ctx, pieces } = window.__S; if (!ctx) return { none: true };
  const rate = ctx.sampleRate, t0 = ctx.currentTime - sec, n = Math.floor(sec * rate), x = new Float64Array(n), many = new Uint8Array(n);
  for (const q of pieces) { const a = Math.round((q.at - t0) * rate), e = Math.min(n, a + q.data.length, Math.round((q.end - t0) * rate)); for (let i = Math.max(0, a); i < e; i++) { x[i] += q.data[i - a]; many[i]++; } }
  const level = (f, from, to) => { let c = 0, d = 0; for (let i = from; i < to; i++) { const w = (2 * Math.PI * f * i) / rate; c += x[i] * Math.cos(w); d += x[i] * Math.sin(w); } return +((2 * Math.hypot(c, d)) / (to - from)).toFixed(3); };
  let y = x.slice();
  // Each pass takes one tone out: a pure one leaves nothing at all.
  for (const f of tones) { const w = 2 * Math.cos((2 * Math.PI * f) / rate), z = new Float64Array(n); for (let i = 2; i < n; i++) z[i] = y[i] - w * y[i - 1] + y[i - 2]; y = z; }
  let click = 0, at = 0, loud = 0, quiet = 0, run = 0, runAt = 0, twice = 0;
  for (let i = 8; i < n; i++) { loud = Math.max(loud, Math.abs(x[i])); twice += many[i] > 1; if (!many[i] || Math.abs(x[i]) < 1e-5) { if (++run > quiet) [quiet, runAt] = [run, i - run]; } else run = 0; if (Math.abs(y[i]) > click) [click, at] = [Math.abs(y[i]), i]; }
  return { seconds: sec, loudest: +loud.toFixed(3), click: +click.toFixed(5), clickAt: +(at / rate).toFixed(2), gapMs: +((quiet / rate) * 1000).toFixed(1), gapAt: +(runAt / rate).toFixed(2), twoAtOnceMs: +((twice / rate) * 1000).toFixed(2), tones: Array.from({ length: Math.floor(sec) }, (_, k) => tones.map((f) => level(f, Math.floor((k + 0.1) * rate), Math.floor((k + 0.9) * rate)))) };
}, [tones, sec]);

/** How it goes on in the small window over <ms>: its playhead against the clock, and how many different pictures a second. */
const runs = async (s, ms, fps = 30) => {
  const x = await s.evaluate(([ms, fps]) => new Promise((done) => { const cv = document.querySelector("canvas"), g = Object.assign(document.createElement("canvas"), { width: 32, height: 18 }).getContext("2d", { willReadFrequently: true }), at = () => +document.querySelector("input[type=range]").value, a = at(), t0 = performance.now(); let n = 0, last = "", stood = 0, f = a, since = t0, shut = false; const P = CanvasRenderingContext2D.prototype, was = P.drawImage; P.drawImage = function (...x) { if (shut && this.canvas === cv) n++; return was.apply(this, x); }; const i = setInterval(() => { if (!shut) try { was.call(g, cv, 0, 0, 32, 18); const h = g.getImageData(0, 0, 32, 18).data.join(); if (h !== last) n++; last = h; } catch { [shut, n] = [true, 0]; /* a video's own pixels can't be read: how often it is drawn */ } const t = performance.now(), v = at(); if (v !== f) [f, since] = [v, t]; else stood = Math.max(stood, t - since); if (t - t0 > ms) { clearInterval(i); P.drawImage = was; done({ ...(shut ? { counted: "draws" } : {}), pictures: +((n * 1000) / (t - t0)).toFixed(1), pace: +(((v - a) / fps / (t - t0)) * 1000).toFixed(3), stood: Math.round(stood) }); } }, 20); }), [ms, fps]); return x;
};
/** The floating preview's window: "<film> – Tomada", and before its page has said so "Tomada preview". The editor's is "Tomada" or "Tomada check". */
const isSmall = (w) => / Tomada$/.test(w.title) || w.title === "Tomada preview";
const PARTS = {
  /** (a) A busy film in the app's own window: <film> <its pictures a second>. */
  film: async (file, fps = "60") => {
    fps = Number(fps);
    await start(film(file)); await watch("at once after opening", fps, 9, 7, 0);
    await wait(3000); await watch("after a rest there", fps, 9, 7, 3000);
    await watch("the whole film", fps, 0, 29, 2500);
    await close(); await start(film(file)); await watch("opened again, at once", fps, 9, 7, 0); await watch("opened again, after a rest", fps, 9, 7, 3000); await close();
  },
  /** (b) Edits while two pure tones play, one of them at half its speed. */
  sound: async () => {
    await start(film("Tone.toma")); await wait(2500);
    const play = async (name, edits) => {
      await go(1); await wait(1500); const a = await now(); await p.evaluate(() => { Object.assign(window.__L, { on: true, d: [], r: [] }); }); await p.keyboard.press("Space"); await wait(1500); const t = Date.now(), did = [];
      for (const [at, what, f] of edits) { await wait(Math.max(0, at * 1000 - (Date.now() - t))); await f(); did.push(`${what} at ${((Date.now() - t) / 1000).toFixed(1)} s`); }
      await wait(Math.max(0, 11000 - (Date.now() - t))); const h = await heard([220, 1000], 10.5), r = await p.evaluate(() => { window.__L.on = false; return window.__L.r; }); await pause();
      const stands = []; let last = r[0][1], at = r[0][0]; for (const [t, f] of r) if (f !== last) { if (t - at > SLOW && last !== a) stands.push([Math.round(t - at), +(last / 30).toFixed(1)]); [last, at] = [f, t]; }
      say(`${name}: ${did.join(", ") || "no edit"}; ${JSON.stringify(h)}; the playhead stands over ${SLOW} ms: ${stands.length ? JSON.stringify(stands) : "never"}`); return { ...h, stands };
    };
    const plain = await play("as a measure", []);
    check("two pure tones are heard whole", plain.tones?.every((q) => q.every((v) => v > 0.03)) && plain.gapMs < 1 && plain.click < 0.001);
    const button = (n) => p.getByRole("button", { name: n, exact: true }).first().click();
    const mute = await play("muted and heard again", [[3, "Mute A1", () => button("Mute A1")], [6, "Unmute A1", () => button("Unmute A1")]]);
    const agent = await play("an agent's edits", [[2, "other words", () => outside("Tone.toma", { op: "update_text", id: "line", text: "After the edit" })], [6, "6 dB quieter", () => outside("Tone.toma", { op: "set_clip_gain", clip: "hum", gain_db: -6 })]]);
    for (const [n, x] of [["muting", mute], ["an agent's edits", agent]]) { check(`no gap in the sound at ${n}`, x.gapMs < 1, `${x.gapMs} ms`); check(`no click at ${n}`, x.click < Math.max(0.001, plain.click * 3), `${x.click}, without edits ${plain.click}`); check(`never two mixes at once at ${n}`, x.twoAtOnceMs < 0.1, `${x.twoAtOnceMs} ms`); check(`the playhead goes on at ${n}`, !x.stands.length, JSON.stringify(x.stands)); }
    check("only A1 is silent while it is muted, and it comes back", mute.tones?.[4][0] < 0.005 && mute.tones[4][1] > 0.03 && mute.tones[8][0] > 0.03, JSON.stringify(mute.tones?.[4])); check("the agent's words are in the app", (await text()).includes("After the edit")); for (const l of newLog().filter((l) => /sound from|error/.test(l))) say("   log:", l.slice(11, 200)); await shot("end"); await close();
  },
  /** (c) Groups that fade, blur and move with clips in them: live preview on, then off. compare.py says how near each is to the export. */
  group: async () => {
    await start(film("Group.toma"));
    for (const on of [true, false]) {
      await setLive(on);
      for (const f of [15, 75, 180, 270]) {
        await go(Math.floor(f / 30), f % 30); await wait(on ? 2000 : 1000); for (let i = 0; i < 60 && /Drawing|Preparing/.test(await text(p.locator("[data-stage]").first())); i++) await wait(500); await wait(1200);
        const r = await p.locator("[data-film-frame]").first().boundingBox(), live = await p.evaluate(() => document.querySelector("canvas[data-live]")?.dataset.live ?? "none");
        await p.mouse.move(2, 2); fs.writeFileSync(path.join(OUT, `group-${on ? "live" : "off"}-${f}.png`), Buffer.from((await c.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } })).data, "base64")); say(`frame ${f}, live preview ${on ? "on" : "off"}: picture ${Math.round(r.width)}x${Math.round(r.height)}, canvas ${live}, at ${await now()}`);
      }
    }
    await setLive(true); await close();
  },
  /** (d) The floating preview, with the two tones. */
  floating: async () => {
    await start(film("Tone.toma")); await wait(2000);
    const flags = execFileSync("powershell", ["-NoProfile", "-c", `(Get-CimInstance Win32_Process | ? { $_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -match '--remote-debugging-port=${PORT}' } | select -first 1).CommandLine -match 'disable-background-timer-throttling'`], { encoding: "utf8" }).trim();
    check("the app's own browser arguments are in force beside the trial's", flags === "True", flags);
    const small = async () => { for (let i = 0; i < 60; i++) { const s = b.contexts().flatMap((x) => x.pages()).find((x) => /preview\.html/.test(x.url())); if (s && (await s.locator("main").count().catch(() => 0))) return s; if (i === 20) { const again = await reach(`http://127.0.0.1:${PORT}`); say("   reached anew:", again.contexts().flatMap((x) => x.pages()).map((x) => x.url()).join(" "), JSON.stringify((await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()).map((x) => [x.type, x.url]))); if (again.contexts().flatMap((x) => x.pages()).some((x) => /preview\.html/.test(x.url()))) b = again; } await wait(250); } for (const x of b.contexts().flatMap((y) => y.pages())) say("   page:", x.url(), (await x.evaluate(() => document.documentElement.outerHTML.slice(0, 200)).catch((e) => e.message)).replace(/\s+/g, " ")); say("   windows:", JSON.stringify(win("windows").windows.map((x) => [x.title, x.visible, x.w, x.high]))); for (const l of newLog().slice(-12)) say("   log:", l.slice(11, 200)); throw new Error("the small window didn't come"); };
    const there = () => win("windows").windows, its = () => there().find(isSmall), editor = () => there().find((w) => /^Tomada/.test(w.title) && !isSmall(w));
    const open = async () => { await p.getByRole("button", { name: "Floating preview" }).click(); const s = await small(); await wait(1200); return s; };
    /** Its buttons are there only while it is pointed at. */
    const press = async (s, name) => { await s.locator("main").hover({ position: { x: 60, y: 60 } }); await wait(250); await s.getByRole("button", { name, exact: typeof name === "string" }).click(); };
    // 1: where and how it stands, moved and sized.
    let s = await open(); let w = its(); const area = win("windows"); say("the small window:", JSON.stringify(w), "work area", area.area);
    check("bottom right, with a margin", w && Math.abs(area.right - (w.x + w.w)) < 60 && Math.abs(area.bottom - (w.y + w.high)) < 60 && area.right > w.x + w.w);
    check("no frame, over all others, not to be minimised", w && w.frame === 0 && w.topmost && !w.canMinimise);
    const px = win("picture", path.join(OUT, "floating-desktop.png"), `${w.x},${w.y},${w.w},${w.high}`); check("nothing white at its corners", px.corners.every((q) => q.split(",").some((v) => Number(v) < 235)), JSON.stringify(px.corners));
    await s.locator("main").hover({ position: { x: 60, y: 60 } }); await s.screenshot({ path: path.join(OUT, "floating-pointed-at.png") }).catch(() => {});
    await s.evaluate(() => { window.__m = 0; addEventListener("pointerdown", () => window.__m++, true); }); win("click", w.x + 80, w.y + 80); const hand = (await s.evaluate(() => window.__m)) > 0; say("   Windows' own mouse reaches it:", hand); const byHand = (what, ok, more) => (hand && (ok || moves) ? check(what, ok, more) : say("not tried", what, "(no mouse here)", more));
    // The same hand on the editor first, whose title and edge are known to work: what it can't move there says nothing about the small one.
    let e0 = editor(); const bar = await p.evaluate(() => { const r = document.querySelector("[data-tauri-drag-region]"); for (let x = 200; x < innerWidth - 200; x += 10) { const q = document.elementFromPoint(x, 12); if (q?.closest("[data-tauri-drag-region]") && !q.closest("button, input, [role=menuitem]")) return x; } return r ? 300 : 0; });
    win("drag", e0.x + 8 + bar, e0.y + 14, 60, 50); let e1 = editor(); const moves = Math.abs(e1.x - e0.x - 60) < 25 && Math.abs(e1.y - e0.y - 50) < 25; say("   the editor by the same hand:", `moved ${e1.x - e0.x}, ${e1.y - e0.y}`);
    win("drag", w.x + Math.round(w.w / 2), w.y + Math.round(w.high / 2), -220, -140); let m = its(); byHand("moves by its picture", Math.abs(m.x - w.x + 220) < 25 && Math.abs(m.y - w.y + 140) < 25, `${m.x - w.x}, ${m.y - w.y}`);
    win("drag", m.x + 2, m.y + Math.round(m.high / 2), -120, 0); const z = its(); byHand("sized at its edge", z.w > m.w + 60, `${m.w}x${m.high} -> ${z.w}x${z.high}`);
    // 2: plays with the editor, live preview on and off.
    await go(1); await press(s, "Play"); await wait(1500); let r = await runs(s, 5000); check("plays, at the film's pace", r.pace > 0.95 && r.pace < 1.05 && r.pictures > (process.env.GITHUB_ACTIONS ? 3 : 15), JSON.stringify(r)); await shot("both"); await s.screenshot({ path: path.join(OUT, "floating-small.png") }).catch(() => {});
    check("both have one playhead", Math.abs((await now()) - (await s.evaluate(() => +document.querySelector("input[type=range]").value))) <= 3); await pause();
    await setLive(false); await go(1); await wait(2500); await p.keyboard.press("Space"); await wait(2000); r = await runs(s, 4000); check("the same with the live preview off", r.pace > 0.9 && r.pictures > 8, JSON.stringify(r)); await pause(); await setLive(true);
    // 3: the editor closed while it plays.
    await go(1); await wait(1500); await p.keyboard.press("Space"); await wait(3500); await close(false); await wait(4500); const h = await heard([220, 1000], 5.5); r = await runs(s, 15000); w = its();
    check("the editor is gone, the small one stays", w?.visible && !editor()?.visible, JSON.stringify([w, editor()])); check("the sound went on without a gap or a click", h.gapMs < 1 && h.click < 0.001 && h.twoAtOnceMs < 0.1 && h.loudest > 0.05, JSON.stringify(h)); check("it plays on at its pace, alone", r.pace > 0.97 && r.pace < 1.03 && r.pictures > (process.env.GITHUB_ACTIONS ? 3 : 15) && r.stood < 250, JSON.stringify(r)); check("a place in the taskbar", w && !w.tool);
    win("picture", path.join(OUT, "floating-alone.png")); const min = Number(args[0] ?? 0); if (min) { const l = []; for (let i = 0; i < min * 4; i++) l.push(await runs(s, 15000)); check(`the same for ${min} more minutes`, l.every((x) => x.pace > 0.95 || x.pictures === 0), JSON.stringify(l.map((x) => x.pace))); }
    if (await s.getByRole("button", { name: "Play" }).count()) { await s.evaluate(() => { const i = document.querySelector("input[type=range]"); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(i, "60"); i.dispatchEvent(new Event("input", { bubbles: true })); }); await press(s, "Play"); await wait(1000); }
    const at = () => s.evaluate(() => +document.querySelector("input[type=range]").value), a0 = await at(), d0 = Date.now(), hid = win("desktop").windows.find((x) => x.h === w.h); await wait(4000); const a1 = await at(); check("Win+D: the playhead goes on", Math.abs((a1 - a0) / 30 / ((Date.now() - d0) / 1000) - 1) < 0.1, `${a1 - a0} frames in ${Date.now() - d0} ms; visible ${hid?.visible}, minimised ${hid?.minimised}`); win("desktop"); await wait(800);
    // 7: another program over the whole screen.
    w = its(); const over = win("over", w.x + Math.round(w.w / 2), w.y + Math.round(w.high / 2), path.join(OUT, "floating-over.png")); check("stays over a program that fills the screen", /tomada|msedgewebview2/i.test(over.seen), over.seen);
    // 4: an agent's edit while only the small one is there.
    if (await s.getByRole("button", { name: "Pause" }).count()) await press(s, "Pause"); await wait(500); const before = await at(), e = await outside("Tone.toma", { op: "add_text", id: "later", text: "While you were away", font: "DM Sans 700", size_px: 60, x: 640, y: 200, start: 55, duration: 2 }); let came = 0; for (let i = 0; i < 100 && !came; i++) { if (/New edit at/.test(await s.locator("main").innerText())) came = Date.now(); else await wait(100); }
    check("an agent's edit is said by itself", !!came, `${came - e.at} ms after it; ${(await s.locator("main").innerText()).replace(/\s*\n\s*/g, " | ").slice(0, 160)}`); check("the playhead stays where it was", (await at()) === before); await s.screenshot({ path: path.join(OUT, "floating-edit.png") }).catch(() => {});
    if (came) { await press(s, "View"); await wait(800); const view = await at(); await press(s, /^Back to/); await wait(800); check("View goes there and Back comes back", view !== before && (await at()) === before, `${before} -> ${view} -> ${await at()}`); }
    // 5: back to the editor; a second start; a double click on another film.
    await press(s, "Open editor"); await wait(2000); check("Open editor: it is back at the same picture, the small one gone", editor()?.visible && !its() && (await now()) === before, `${await now()}`); check("with the agent's words", (await text()).includes("While you were away"), (await text()).slice(-200));
    s = await open(); await close(false); await wait(1500); spawn(EXE, [], { env: ENV, stdio: "ignore" }); await wait(3500); check("Tomada started again: the editor is back, the small one stays", editor()?.visible && !!its());
    await close(false); await wait(1500); spawn(EXE, [film("Group.toma")], { env: ENV, stdio: "ignore" }); await wait(6000); s = await small(); const its2 = await s.title(); check("another film double-clicked: it is open, and the small one shows it", editor()?.visible && /^Group/.test(its2) && /Group/.test(await text()), its2); say("   in the taskbar the small window is called:", its()?.title);
    // 6: both closed, with a last edit.
    await go(1); const head = (await outside("Group.toma")).head_revision; await p.getByRole("button", { name: "Hide V1", exact: true }).first().click().catch(() => {}); await close(false); await wait(300); s = await small(); await press(s, "Close the preview"); let gone = 0; for (let i = 0; i < 40 && !gone; i++) { await wait(500); if (!programs().length) gone = (i + 1) / 2; }
    check("both closed: Tomada ends, no engine left", !!gone, gone ? `after ${gone} s` : programs().join(" ")); const after = (await outside("Group.toma")).head_revision; check("the last edit is saved", after === head + 1, `${head} -> ${after}`);
  },
  /** Why the small window can't be moved or sized: what its page hears, what Tauri answers, what Windows has there. */
  probe: async () => {
    await start(film("Tone.toma")); await wait(2000); await p.getByRole("button", { name: "Floating preview" }).click(); await wait(6000);
    b = await reach(`http://127.0.0.1:${PORT}`); const all = b.contexts().flatMap((x) => x.pages()), s = all.find((x) => /preview\.html/.test(x.url())), q = all.find((x) => !/preview\.html/.test(x.url())), its = () => win("windows").windows.find(isSmall);
    let w = its(); say("window", JSON.stringify(w), JSON.stringify(win("inside", w.h)));
    await s.evaluate(() => { window.__e = []; for (const n of ["pointerdown", "pointerup", "pointercancel", "mousedown", "lostpointercapture"]) addEventListener(n, (e) => window.__e.push(`${n} ${e.button} ${e.target.tagName}.${String(e.target.className).slice(0, 20)}`), true); });
    const own = await q.evaluate(async () => { const T = window.__TAURI_INTERNALS__, ask = (c) => T.invoke(`plugin:window|${c}`, { label: "preview" }).then((v) => v, (e) => `REFUSED ${e}`); return { locked: Object.isFrozen(T) || !Object.getOwnPropertyDescriptor(T, "invoke")?.writable, resizable: await ask("is_resizable"), decorated: await ask("is_decorated"), start: await ask("start_dragging") }; }); say("Tauri says:", JSON.stringify(own)); await wait(800);
    const e = win("windows").windows.find((x) => /^Tomada check/.test(x.title)); say("the editor inside:", JSON.stringify(win("inside", e.h)));
    w = its(); say("the small one, slowly by its picture:", JSON.stringify(win("slow", w.h, w.x + 240, w.y + 135).seen)); say("heard:", JSON.stringify(await s.evaluate(() => window.__e)));
    w = its(); say("slowly by its left edge:", JSON.stringify(win("slow", w.h, w.x + 2, w.y + 135).seen));
  },
  /** Each step of a move by hand: what the page hears, what is asked of the native side, and what comes of it. */
  move: async () => {
    await start(film("Tone.toma")); await wait(3000); await p.getByRole("button", { name: "Floating preview" }).click(); await wait(6000);
    b = await reach(`http://127.0.0.1:${PORT}`); const all = b.contexts().flatMap((x) => x.pages()), s = all.find((x) => /preview\.html/.test(x.url())), q = all.find((x) => !/preview\.html/.test(x.url())), its = () => { const w = win("windows").windows.find((w) => w.topmost && w.w < 700 && w.visible); return w && { h: w.h, x: w.x, y: w.y, w: w.w, high: w.high }; };
    for (const [n, x] of [["editor", q], ["small", s]]) { x.on("console", (m) => say(`   ${n} says ${m.type()}:`, m.text().slice(0, 300))); x.on("pageerror", (e) => say(`   ${n} error:`, String(e.message).slice(0, 300))); }
    const w = its(); say("window", JSON.stringify(w), "by the page", JSON.stringify(await s.evaluate(() => [screenX, screenY, innerWidth, innerHeight, devicePixelRatio])));
    const ask = (c, a = {}) => q.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a).then((v) => v ?? "done", (e) => `REFUSED ${e?.message ?? JSON.stringify(e)}`), [c, a]);
    say("preview_place:", JSON.stringify(await ask("preview_place"))); say("place_preview 30 to the left:", JSON.stringify(await ask("place_preview", { x: w.x - 30, y: w.y, width: w.w, height: w.high }))); await wait(300); say("now", JSON.stringify(its()));
    // By a hand: as far as the hand went, whatever was held; a click before, in between and after moves nothing.
    const near = (a, b) => Math.abs(a - b) <= 2, pull = (what, fx, fy, dx, dy, want) => { const f = its(); win("click", f.x + 120, f.y + 90); const c = its(); check("a click moves nothing", JSON.stringify(c) === JSON.stringify(f)); win("drag", f.x + fx(f), f.y + fy(f), dx, dy); const t = its(), g = { x: t.x - f.x, y: t.y - f.y, w: t.w - f.w, high: t.high - f.high }; check(what, Object.keys(want).every((k) => near(g[k], want[k])) && near(t.w / t.high * 90, 160), JSON.stringify(g)); };
    const mid = (k) => (f) => Math.round(f[k] / 2), low = () => 2, far = (k) => (f) => f[k] - 3;
    pull("moved left and up", mid("w"), mid("high"), -120, -80, { x: -120, y: -80, w: 0, high: 0 });
    pull("moved right and down", mid("w"), mid("high"), 90, 60, { x: 90, y: 60, w: 0, high: 0 });
    pull("wider by its left edge, the right one still", low, mid("high"), -160, 0, { x: -160, y: 0, w: 160, high: 90 });
    pull("narrower by its right edge", far("w"), mid("high"), -80, 0, { x: 0, y: 0, w: -80, high: -45 });
    pull("higher by its top edge, the bottom one still", mid("w"), low, 0, -45, { x: 0, y: -45, w: 80, high: 45 });
    pull("smaller by its corner", far("w"), far("high"), -160, -90, { x: 0, y: 0, w: -160, high: -90 });
    pull("no smaller than its controls need", far("w"), far("high"), -400, -300, { x: 0, y: 0, w: -240, high: -135 });
    const e = its(); win("drag", e.x + 60, e.y + 65, 0, 0); await wait(300); check("not while nothing is held", JSON.stringify(its()) === JSON.stringify(e)); say("in the end", JSON.stringify(its()));
  },
  /** Who is busy while nothing goes on: by program, and what the page draws. */
  rest: async () => {
    const busy = (sec) => JSON.parse(execFileSync("powershell", ["-NoProfile", "-c", `$f = { Get-Process tomada*,msedgewebview2,ffmpeg -ea 0 | % { $k = if ($_.Name -eq 'msedgewebview2') { ((Get-CimInstance Win32_Process -Filter "ProcessId=$($_.Id)").CommandLine -replace '.*--type=([a-z-]+).*','$1').Split(' ')[0] -replace '.*exe.*','browser' } else { $_.Name }; [pscustomobject]@{ k = "$k $($_.Id)"; t = $_.TotalProcessorTime.TotalMilliseconds } } }; $a = & $f; Start-Sleep ${sec}; $b = & $f; $o = [ordered]@{}; foreach ($x in $b) { $was = ($a | ? k -eq $x.k).t; if ($null -ne $was) { $d = [math]::Round(($x.t - $was) / ${sec} / 10, 1); if ($d -ge 0.2) { $o[$x.k] = $d } } }; $o | ConvertTo-Json -Compress`], { encoding: "utf8" }).trim() || "{}");
    const count = (q) => q.evaluate(async () => { const n = { frames: 0, copies: 0, uploads: 0, timers: 0 }, D = CanvasRenderingContext2D.prototype, G = WebGL2RenderingContext.prototype, [d, t, i, r] = [D.drawImage, G.texSubImage2D, window.setTimeout, window.requestAnimationFrame]; D.drawImage = function (...x) { n.copies++; return d.apply(this, x); }; G.texSubImage2D = function (...x) { n.uploads++; return t.apply(this, x); }; window.setTimeout = (...x) => (n.timers++, i(...x)); window.requestAnimationFrame = (f) => (n.frames++, r.call(window, f)); await new Promise((o) => i(o, 5000)); [D.drawImage, G.texSubImage2D, window.setTimeout, window.requestAnimationFrame] = [d, t, i, r]; return { ...n, live: document.querySelector("canvas[data-live]")?.dataset.live, hidden: document.hidden }; });
    await start(film(args[0] ?? "Tone.toma")); await wait(4000); await go(1); await wait(8000);
    say("the editor alone:", JSON.stringify(busy(10)), JSON.stringify(await count(p)));
    await p.getByRole("button", { name: "Floating preview" }).click(); await wait(6000); say("both:", JSON.stringify(busy(10)), JSON.stringify(await count(p)));
    await close(false); await wait(8000); say("the small one alone:", JSON.stringify(busy(10))); await letGo(); await wait(8000); say("the same, and nobody looks into its pages:", JSON.stringify(busy(20))); b = await reach(`http://127.0.0.1:${PORT}`);
  },
  /** (d8) What it takes, playing and at rest: the editor alone, both, the small one alone. <film> */
  use: async (file = "Tone.toma", fps = 30) => {
    await start(film(file)); await wait(4000); const say3 = async (n) => { await go(1).catch(() => {}); await p.evaluate(() => 0); say(`${n}, playing:`, JSON.stringify(win("use", 10))); };
    await p.keyboard.press("Space"); await wait(1000); await say3("the editor alone"); await pause(); await wait(3000); say("the editor alone, at rest:", JSON.stringify(win("use", 15)));
    await p.getByRole("button", { name: "Floating preview" }).click(); await wait(2500); await go(1); await p.keyboard.press("Space"); await wait(1000); say("both, playing:", JSON.stringify(win("use", 10))); const tiny = async () => { for (let i = 0; i < 40; i++) { b = await reach(`http://127.0.0.1:${PORT}`); const q = b.contexts().flatMap((x) => x.pages()).find((x) => /preview\.html/.test(x.url())); if (q) return q; await b.close(); await wait(250); } throw new Error("the small window can't be reached"); };
    await go(1); say("both, playing, pictures a second in the small one:", JSON.stringify(await runs(await tiny(), 8000, Number(fps)))); /* A film of half a minute would end before the next measure does. */ await go(1); await close(false); await wait(2000); say("the small one alone, playing:", JSON.stringify(win("use", 10)));
    b = await reach(`http://127.0.0.1:${PORT}`); let s = b.contexts().flatMap((x) => x.pages()).find((x) => /preview\.html/.test(x.url())); if (await s.getByRole("button", { name: "Pause" }).count()) { await s.locator("main").hover(); await s.getByRole("button", { name: "Pause" }).click(); }; /* Looked into, the hidden page counts as seen and goes on drawing. */ await letGo(); await wait(8000); say("the small one alone, at rest:", JSON.stringify(win("use", 15))); b = await reach(`http://127.0.0.1:${PORT}`); s = b.contexts().flatMap((x) => x.pages()).find((x) => /preview\.html/.test(x.url())); await s.locator("main").hover(); await s.getByRole("button", { name: "Close the preview" }).click(); for (let i = 0; i < 40 && programs().length; i++) await sleep(500); check("nothing of Tomada is left running", !programs().length);
  },
  /** To the end of each film, and Play again: from its top. <film,route>... */
  again: async (...films) => {
    for (const f of films.length ? films : ["Cut.toma,elements", "CutMixed.toma,scheduled"]) {
      const [file, route] = f.split(","); await start(film(file)); await wait(2500); const slider = p.locator('[role=slider][aria-label="Playhead"]'), end = Number(await slider.getAttribute("aria-valuemax"));
      for (const tight of route === "scheduled" ? [false, true] : [false]) {
      // The picture comes to the end a moment before its sound is out, as on a quick machine: from there Play once played the last frame alone.
      if (tight) await p.evaluate(() => { const g = AudioContext.prototype.getOutputTimestamp; AudioContext.prototype.getOutputTimestamp = function () { const t = g.call(this); return t.contextTime ? { contextTime: t.contextTime + 0.06, performanceTime: t.performanceTime } : t; }; });
      const name = `${file}${tight ? ", the sound's end after the picture's" : ""}`;
      await slider.focus(); await p.keyboard.press("End"); for (let i = 0; i < 3; i++) await p.keyboard.press("PageDown"); await blur(); await wait(1500); const from = await now();
      await p.keyboard.press("Space"); await wait(1500); const by = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route"); for (let i = 0; i < 60 && (await playing()); i++) await wait(100); await wait(600); const at = await now();
      check(`${name}: plays to its end and stops there (${by})`, !(await playing()) && at === end && by === route, `from ${from} to ${at} of ${end}`);
      const seen = []; const t = Date.now(); await p.keyboard.press("Space"); while (Date.now() - t < 4000) { seen.push(await now()); await wait(60); } const first = seen.findIndex((x) => x < end - 90), on = await playing(); await pause();
      check(`${name}: Play again begins at the top and goes on`, on && first >= 0 && seen[first] < 45 && seen.at(-1) > 45 && seen.at(-1) < 130, `${seen[0]}, then ${seen.slice(Math.max(0, first), first + 4).join(", ")} … ${seen.at(-1)}`);
      }
      await close();
    }
  },
  /** The same seven cuts of a real talk again and again, <passes> times by media elements and <mixed> by the engine's mix: what comes out is judged by listen.py. */
  cuts: async (passes = 6, mixed = 2) => {
    // Each stretch begins some seconds before its cuts, as somebody watching comes to them.
    // On GitHub a tick came at the last cut alone, in half of the plays: that one three times.
    const PLAYS = [[3, 6], [38, 6], [62, 6], [75, 14], [101, 7], [101, 7], [101, 7]];
    for (const [file, route, n] of [["Cut", "elements", Number(passes)], ["CutMixed", "scheduled", Number(mixed)]]) {
      await start(film(`${file}.toma`)); await tap(); await wait(3000); const routes = new Set();
      let k = 0; for (let i = 1; i <= n; i++) for (const [from, sec] of PLAYS) routes.add(await record(`${file}-${++k}-${from}-${sec}`, sec, from));
      check(`${file} is played by: ${route}`, routes.size === 1 && routes.has(route), [...routes].join(", ")); for (const l of newLog().filter((l) => /error|broke|stood still/.test(l))) say("   log:", l.slice(11, 200)); await close();
    }
  },
  /** How early a piece has to end for no tick at a cut, on a build that takes it from outside (trial.early): each way in turn, so that a slow moment of the machine meets them all. */
  early: async (_n, rounds = 1, ...ways) => {
    ways = ways.length ? ways : ["off", "0", "15", "30", "45"]; await start(film("Cut.toma")); await tap(); await wait(3000); let k = 0;
    for (let i = 0; i < Number(rounds); i++) for (const [from, sec] of [[101, 5], [101, 5], [101, 5], [101, 5], [101, 5], [3, 5]]) for (const w of ways) {
      await p.evaluate((w) => localStorage.setItem("trial.early", w), w); await record(`Cut@${w}-${++k}-${from}-${sec}`, sec, from);
    }
    await p.evaluate(() => localStorage.removeItem("trial.early")); await close();
  },
  /** Edits while media elements play: pieces split ahead of the playhead, where the sound has to carry on, and one made quieter while it is heard. */
  splits: async () => {
    const F = "Cut.toma"; await start(film(F)); await tap(); await wait(3000); const did = {};
    const route = await Promise.all([record("splits-1-8-14", 14, 8), (async () => {
      while ((await now()) < 8 * 30 || !(await playing())) await wait(50);
      await wait(1500); await outside(F, ...[["music", 14, "m2"], ["m2", "31/2", "m3"]].map(([id, at, new_id]) => ({ op: "split_clip", id, at, new_id }))); did.split = (await now()) / 30;
      while ((await now()) < 18 * 30) await wait(50); await outside(F, { op: "set_clip_gain", clip: "m3", gain_db: -6 }); await wait(300); did.quieter = (await now()) / 30;
    })()]).then((r) => r[0]);
    const clips = (await says(F, "project_status", { detail: "full" })).state.timeline.clips.filter((q) => q.stream === "audio" && Number(q.track) === 3).map((q) => [q.id, q.start, q.duration]);
    check("played by media elements, and split before the playhead was there", route === "elements" && did.split < 13.8, JSON.stringify({ did, clips })); await close();
  },
  /** Ums and pauses out of a real talk, with the real model, through the chat with Claude Code and a stand-in for its model. */
  tighten: async () => {
    const F = "Talk.toma", log = path.join(OUT, "speech-model.txt"), home = path.join(OUT, "claude-home"); fs.rmSync(log, { force: true }); fs.mkdirSync(home, { recursive: true });
    const model = spawn(process.execPath, [path.join(HERE, "speechmodel.mjs"), "8771", F, log], { stdio: "ignore", windowsHide: true });
    try {
      await start(film(F), { TOMADA_MODELS: process.env.SLOT_MODELS, CLAUDE_CONFIG_DIR: home, ANTHROPIC_BASE_URL: "http://127.0.0.1:8771", ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", PATH: `${process.env.SLOT_CLAUDE};${process.env.PATH}` });
      fs.mkdirSync(path.join(FILMS, "exports"), { recursive: true }); await tap(); await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText(/^(Agent|Chat)$/).first().click(); await wait(800); const on = p.getByRole("button", { name: "Connect Claude Code", exact: true }); if (await on.count()) await on.click(); await wait(800); await p.keyboard.press("Escape");
      const panel = p.locator("aside[aria-label='Right panels']"); await p.getByRole("tab", { name: /^(Agent|Chat)$/ }).first().click(); await wait(2500);
      /** One request, to its end: what the reply says and which steps it took. */
      const ask = async (words, end, min = 5) => {
        const n = await panel.locator("article[aria-busy]").count(); await panel.getByRole("textbox").last().click(); await p.keyboard.type(words); await p.keyboard.press("Enter"); const t = Date.now(), live = new Set(), last = panel.locator("article[aria-busy]").last();
        while (Date.now() - t < min * 60000) { if ((await panel.locator("article[aria-busy]").count()) > n) { const l = await text(last).catch(() => ""); const w = /(Finding ums and pauses|Taking out ums and pauses|Listening to what is said|Making captions)/.exec(l)?.[1]; if (w) live.add(w); if ((await last.getAttribute("aria-busy").catch(() => "true")) === "false") break; } await wait(150); }
        await wait(1500); const l = await text(last), d = last.locator("details summary"); if (await d.count()) await d.click(); await wait(300); const steps = await last.locator("li").allInnerTexts(); say(`the chat, asked "${words}":`, l, "| steps:", steps.join(", "), "| while it ran:", [...live].join(", ") || "too quick to see", `| ${Math.round((Date.now() - t) / 1000)} s`); check(`it answers "${end}"`, l.includes(end)); return { said: l, steps };
      };
      const full = async () => { const s = await says(F, "project_status", { detail: "full" }); return { head: s.head_revision, tl: s.state.timeline, layers: s.state.layers, all: JSON.stringify(s.state) }; }, sec = (v) => { const [a, b = 1] = String(v).split("/").map(Number); return a / b; };
      const heardWords = async () => { const out = []; let start; do { const r = await says(F, "transcribe", start ? { start } : {}); out.push(...r.said.flatMap((q) => q.words)); start = r.next_start; } while (start); return out; };
      let a = await ask("Make captions of what is said", "The captions are there.", 25); check("the captions count as one edit", /1 edit on the timeline/.test(a.said));
      const was = await full(), wordsWas = await heardWords(); say(`the film has ${was.tl.captions.cues.length} captions, ${wordsWas.length} words, fillers: ${wordsWas.filter((w) => w[4] === "filler").map((w) => `${w[0]} ${w[1] / 1000}`).join(", ")}`); await shot("captions");
      a = await ask("What ums and pauses would go?", "This would go."); check("the list counts as no edit", !/edit/.test(a.said), a.said); check("the step says that it only looks", a.steps.some((s) => /Find ums and pauses/.test(s)), a.steps.join(", ")); let is = await full(); check("nothing was changed by the list", is.head === was.head && is.all === was.all, `${was.head} -> ${is.head}`);
      await record("before", 118);
      a = await ask("Take them out", "They are out."); check("the cut counts as one edit", /1 edit on the timeline/.test(a.said), a.said); check("the step says what it does", a.steps.some((s) => /Take out ums and pauses/.test(s)), a.steps.join(", ")); is = await full(); check("one revision", is.head === was.head + 1, `${was.head} -> ${is.head}`);
      const answers = fs.readFileSync(log, "utf8").split("\n").filter((l) => l.includes("answer to mcp__tomada__speech_tighten")); for (const l of answers) say("   the engine:", l.slice(0, 2500));
      // What went, by the film itself: where each kept word was and is.
      const done = await heardWords(), goes = [], pairs = []; let j = 0; for (const w of wordsWas) { if (done[j] && done[j][0] === w[0]) { pairs.push([w[1] / 1000, done[j][1] / 1000]); j++; } else goes.push(`${w[0]} ${w[1] / 1000}`); } say("words gone:", goes.join(", ") || "none"); check("only fillers went, every other word is still said, in order", j === done.length && goes.length === wordsWas.length - done.length && wordsWas.filter((w) => w[4] !== "filler").length <= done.length, `${wordsWas.length} -> ${done.length}`);
      const shift = (t) => { let q = pairs[0]; for (const x of pairs) if (x[0] <= t + 0.02) q = x; return q[0] - q[1]; }, end = (tl) => Math.max(...tl.clips.filter((c) => c.id.startsWith("talk")).map((c) => sec(c.start) + sec(c.duration))), short = end(was.tl) - end(is.tl); say(`the film is ${short.toFixed(3)} s shorter, the talk is in ${is.tl.clips.filter((c) => c.stream === "video").length} pieces`); check("there is something to hear across: at least five cuts", is.tl.clips.filter((c) => c.stream === "video").length > 5);
      // Every caption by its first word that is still there.
      const plain = (t) => t.replace(/\s+/g, " ").trim(), off = []; let same = 0; for (const q of is.tl.captions.cues) { const o = was.tl.captions.cues.find((x) => x.id === q.id); if (!o) { off.push(`${q.id} is new`); continue; } if (plain(o.text) === plain(q.text)) same++; const w = pairs.find((x) => x[0] >= sec(o.start) - 0.05 && x[0] < sec(o.end)); if (!w) continue; const d = sec(q.start) - w[1] - (sec(o.start) - w[0]); if (Math.abs(d) > 0.3) off.push(`${plain(q.text).slice(0, 20)} ${d.toFixed(3)}`); }
      say(`captions: ${was.tl.captions.cues.length} -> ${is.tl.captions.cues.length}, ${same} with the same words`); const um = (s) => s.tl.captions.cues.filter((q) => /\b(uh|um)\b/i.test(q.text)).map((q) => `${plain(q.text)} ${sec(q.start).toFixed(1)}`); say("captions with an um: before", um(was).join("; ") || "none", "| after", um(is).join("; ") || "none"); check("the captions are with their words", !off.length, off.slice(0, 6).join("; "));
      const title = (s) => s.layers.find((l) => l.id === "title"), t0 = title(was), t1 = title(is), at = (l) => sec(l.start ?? l.motion?.start); say("the title:", JSON.stringify([t0, t1]).slice(0, 700)); check("the title is over the same words", Math.abs(at(t0) - at(t1) - shift(at(t0))) < 0.3, `${at(t0)} -> ${at(t1)}, its words moved by ${shift(at(t0)).toFixed(3)}`);
      const music = (s) => s.tl.clips.filter((c) => c.track === 3 && c.stream === "audio").sort((x, y) => sec(x.start) - sec(y.start)), m = music(is); check("the music goes on in one piece to the end", m.length === 1 && sec(m[0].start) === 0 && sec(m[0].source_in) === 0 && Math.abs(sec(m[0].duration) - end(is.tl)) < 0.05, JSON.stringify(m.map((c) => [c.start, c.source_in, c.duration])));
      await says(F, "render_audio", { output: "exports/after.wav", overwrite: true }); fs.writeFileSync(path.join(OUT, "cuts.json"), JSON.stringify(is.tl.clips.filter((c) => c.stream === "video").map((c) => sec(c.start)).filter(Boolean).sort((x, y) => x - y)));
      const long = Math.floor(end(is.tl)) - 1; await record("after", long);
      await p.evaluate(() => localStorage.setItem("tomada.scheduledAudio", "1")); await setLive(false); await setLive(true); await record("after-mixed", long); await p.evaluate(() => localStorage.removeItem("tomada.scheduledAudio"));
      await blur(); await p.keyboard.press("Control+z"); await wait(4000); await shot("undone"); is = await full(); check("one Undo brings everything back", is.all === was.all, `revision ${is.head}`); await says(F, "render_audio", { output: "exports/before.wav", overwrite: true });
      for (const l of newLog().filter((l) => /error|broke/.test(l))) say("   log:", l.slice(11, 200)); await close();
    } finally { model.kill(); }
  },
  /** (f) What is said, with the real model and its download, through the chat with Claude Code and a stand-in for its model. */
  speech: async () => {
    const log = path.join(OUT, "speech-model.txt"), home = path.join(OUT, "claude-home"); fs.rmSync(log, { force: true }); fs.mkdirSync(home, { recursive: true });
    const model = spawn(process.execPath, [path.join(HERE, "speechmodel.mjs"), "8771", "Speech.toma", log], { stdio: "ignore", windowsHide: true });
    try {
      await start(film("Speech.toma"), { TOMADA_MODELS: process.env.SLOT_MODELS, CLAUDE_CONFIG_DIR: home, ANTHROPIC_BASE_URL: "http://127.0.0.1:8771", ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", PATH: `${process.env.SLOT_CLAUDE};${process.env.PATH}` });
      await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText(/^(Agent|Chat)$/).first().click(); await wait(800); const on = p.getByRole("button", { name: "Connect Claude Code", exact: true }); if (await on.count()) await on.click(); await wait(800); await p.keyboard.press("Escape");
      const panel = p.locator("aside[aria-label='Right panels']"); await p.getByRole("tab", { name: /^(Agent|Chat)$/ }).first().click(); await wait(2500); await panel.getByRole("textbox").last().click(); await p.keyboard.type("Make captions of what is said"); await p.keyboard.press("Enter"); const t = Date.now(), words = new Set();
      while (Date.now() - t < 25 * 60000 && !/captions are there|went wrong|broke off|try again/i.test(await text(panel))) { const l = /(Listening to what is said|Making captions|Reading the project)/.exec(await text(panel))?.[1]; if (l && !words.has(l)) { words.add(l); say("the chat says:", l, `after ${Math.round((Date.now() - t) / 1000)} s`); } await wait(700); }
      await wait(2000); await shot("chat"); const said = await text(panel); check("captions from speech, by the chat", /captions are there/i.test(said), `${Math.round((Date.now() - t) / 1000)} s; ${said.slice(0, 260)}`); check("they count as an edit", /1 edit on the timeline/.test(said));
      const cues = (await outside("Speech.toma")).head_revision; say("the film is at revision", cues); say(fs.readFileSync(log, "utf8").slice(0, 6000)); for (const l of newLog().filter((l) => /error|broke/.test(l))) say("   log:", l.slice(11, 200)); await close();
    } finally { model.kill(); }
  },
};
let failed = "";
const LIMIT = Number(process.env.SLOT_LIMIT ?? { film: 6, sound: 3, group: 4, floating: 9, use: 5, speech: 28, tighten: 40, cuts: 14 }[part] ?? 5);
setTimeout(() => { say("BROKE OFF: longer than", LIMIT, "minutes"); for (const n of programs()) say("still running:", n); process.exit(3); }, LIMIT * 60000).unref();
try { await PARTS[part](...args); } catch (e) { failed = e.message.split("\n")[0]; bad++; say("BROKE OFF", failed.slice(0, 400)); await Promise.race([sleep(8000), (async () => { try { await shot("broke-off"); say("   on screen:", (await text()).slice(0, 500)); } catch {} })()]); }
if (failed) for (const n of programs()) say("still running:", n);
say(bad ? `${bad} WRONG` : "all good");
process.exit(bad ? 1 : 0);
