// home.mjs make|look <new|old>: the start page with projects nobody opened, in the installed app. make: the projects, by the app's own engine as an agent would.
import { createRequire } from "node:module"; import fs from "node:fs"; import { createHash } from "node:crypto"; import { execSync, spawn } from "node:child_process";
const [what, which] = process.argv.slice(2), T = `${process.env.USERPROFILE}\\Documents\\Tomada`, APP = `${process.env.LOCALAPPDATA}\\Tomada`, sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0; const check = (w, ok, more = "") => { if (!ok && which !== "old") bad++; console.log(ok ? "good " : which === "old" ? "before" : "WRONG", w, more); };
const files = () => fs.readdirSync(T).filter((f) => /\.toma$/.test(f)).sort(), sums = () => Object.fromEntries(files().map((f) => [f, `${createHash("sha256").update(fs.readFileSync(`${T}\\${f}`)).digest("hex")} ${fs.statSync(`${T}\\${f}`).mtimeMs}`]));

if (what === "make") {
  const engine = async (home) => { const e = spawn(`${APP}\\tomada-mcp.exe`, ["--no-app", "--root", T], { stdio: ["pipe", "pipe", "ignore"], env: { ...process.env, TOMADA_HOME: home }, windowsHide: true }); let k = 0, buf = ""; const asked = new Map();
    e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); asked.get(m.id)?.(m); } });
    const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); }); await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "agent", version: "1" } });
    return { call: async (name, args) => { const r = await rpc("tools/call", { name, arguments: args }); const s = r.result?.structuredContent ?? JSON.parse(r.result.content[0].text); if (r.result?.isError) throw new Error(`${name}: ${JSON.stringify(s).slice(0, 300)}`); return s; }, end: () => e.kill() }; };
  const a = await engine("C:\\out-home");
  const film = async (file, name, clips, ops = []) => { await a.call("project_create", { project: file, width: 1920, height: 1080, frame_rate: "30" }); let at = 0; const all = name ? [{ op: "set_project_name", name }] : [];
    for (const [clip, from, length] of clips) { const m = await a.call("media_import", { project: file, path: `media/${clip}.mp4` }); all.push({ op: "add_clip", id: `c${at}`, media: m.hash ?? m.media?.hash, stream: "video", track: 0, start: at, source_in: from, duration: length }); at += length; }
    const { head_revision } = await a.call("project_status", { project: file }); if (all.length + ops.length) await a.call("edit_apply", { project: file, expected_revision: head_revision, label: "made", ops: [...all, ...ops] }); };
  const text = (words, start, color = "#ffffff") => ({ op: "add_text", id: "title", text: words, font: "DM Sans 700", size_px: 170, x: 960, y: 580, align: "center", color, start, duration: 4 });
  await film("cut 7.toma", "Low tide", [["Waves", 0, 4], ["Beach", 0, 3]]); await film("agent-final-2.toma", "Evening swim", [["Sunset", 1, 4]]); await film("test.toma", null, [["Pier", 0, 5]]);
  await film("title.toma", "Paper boats", [], [text("Paper boats", 3, "#a9c1ff")]); await film("nothing.toma", null, []); await film("copy of cut 7.toma", "Low tide", [["Beach", 2, 4]]);
  const about = { name: "wash", version: "1.0.0", description: "Mixes the picture.", use_when: "Never.", fails_when: "Always.", kind: "filter", inputs: ["picture"], params: [] };
  await film("from a stranger.toma", "From a stranger", [["Pier", 2, 4]]); await a.call("effect_create", { project: "from a stranger.toma", source: `/* tomada effect\n${JSON.stringify(about)}\n*/\nfn effect(uv: vec2f) -> vec4f { return sample(uv).bgra; }\n` });
  const s = await a.call("project_status", { project: "from a stranger.toma" }); await a.call("edit_apply", { project: "from a stranger.toma", expected_revision: s.head_revision, label: "look", ops: [{ op: "add_effect", clip: "c0", effect: "wash", id: "w" }] }); a.end(); await sleep(1000);
  fs.writeFileSync(`${T}\\torn.toma`, "not a project"); for (const [f, v] of [["from a newer one", 9], ["very old", 1]]) { fs.copyFileSync(`${T}\\test.toma`, `${T}\\${f}.toma`); execSync(`python -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('PRAGMA user_version = ${v}'); c.commit(); c.close()" "${T}\\${f}.toma"`); }
  for (let i = 1; i <= 50; i++) fs.copyFileSync(`${T}\\${["cut 7", "agent-final-2", "test"][i % 3]}.toma`, `${T}\\zz ${String(i).padStart(2, "0")}.toma`);
  const order = ["cut 7", "agent-final-2", "By the sea", "title", "nothing", "torn", "from a newer one", "from a stranger", "very old", "copy of cut 7", "test"]; for (const f of files()) { const i = order.indexOf(f.replace(".toma", "")), days = i < 0 ? 30 + +f.slice(3, 5) : i; const t = new Date(Date.now() - days * 864e5 - 36e5); fs.utimesSync(`${T}\\${f}`, t, t); }
  fs.writeFileSync("C:/in/sums.json", JSON.stringify(sums())); console.log("made", files().length, "projects"); process.exit(0);
}

const { chromium } = createRequire("C:/in/x.js")("playwright-core"); let b, p; const t0 = Date.now();
const engines = () => +execSync('powershell -NoProfile -Command "@(Get-Process tomada-mcp -ea 0).Count"').toString().trim();
spawn(`${APP}\\tomada-desktop.exe`, [], { detached: true, stdio: "ignore" }).unref();
for (let i = 0; i < 300 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(100));
for (let i = 0; i < 200 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(50);
p.setDefaultTimeout(20000); p.on("pageerror", (e) => check("no error in the page", false, e.message.slice(0, 200))); const c = await p.context().newCDPSession(p);
const list = p.getByRole("list", { name: "Recent projects" }), shot = async (n) => { fs.writeFileSync(`C:/out/${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64")); console.log("shot", n); };
await list.waitFor({ timeout: 60000 }); console.log("PAGE cards after", Date.now() - t0, "ms; in the page", await p.evaluate(() => Math.round(performance.now())), "ms");
await c.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1.5, mobile: false }); await shot("first");
const band = p.getByRole("complementary", { name: /Tomada counts/ }); if (await band.count()) await band.getByRole("button", { name: "OK" }).click();
const cards = () => p.evaluate(() => [...document.querySelectorAll("section [class*=heroStill], li [class*=still]")].map((s) => { const li = s.closest("li, section"), r = s.getBoundingClientRect(); return { name: (li.querySelector("h1, [class*=cardName]") ?? li).textContent, says: s.textContent, img: !!s.querySelector("img"), meta: li.querySelector("[class*=cardMeta], p")?.textContent, seen: r.bottom > 48 && r.top < innerHeight }; }));
const calm = async (ms) => { let last = "", since = Date.now(); for (const end = Date.now() + ms; Date.now() < end; await sleep(400)) { const now = JSON.stringify(await cards()); if (now !== last) { last = now; since = Date.now(); } else if (Date.now() - since > 7000) break; } return since; };
const jank = await p.evaluate(() => { globalThis.gaps = []; let last = performance.now(); const f = (t) => { gaps.push(t - last); last = t; requestAnimationFrame(f); }; requestAnimationFrame(f); return true; });
const start = Date.now(), at = await calm(100000); let all = await cards(); await shot("looked"); console.log("PAGE looked for", at - start, "ms; longest standstill", jank && (await p.evaluate(() => Math.round(Math.max(...gaps)))), "ms"); console.log("PAGE", JSON.stringify(all.filter((x) => x.seen || x.img)));
if (which !== "old") {
  const of = (n) => all.find((x) => x.name === n) ?? {}, seen = all.filter((x) => x.seen);
  for (const n of ["Low tide", "Evening swim", "By the sea", "Paper boats"]) check(`${n} has its picture`, of(n).img, JSON.stringify(of(n)));
  for (const [n, w] of [["nothing", "Empty project"], ["torn", "Can’t be opened"], ["from a newer one", "Needs a newer Tomada"], ["From a stranger", "No picture yet"], ["very old", "No picture yet"]]) check(`${n} says ${w}`, of(n).says === w, JSON.stringify(of(n)));
  check("no card says In workspace", !all.some((x) => /In workspace/.test(x.meta))); check("copies of one name are told apart by their files", all.filter((x) => x.name === "Low tide").every((x) => /\.toma/.test(x.meta)), JSON.stringify(all.filter((x) => x.name === "Low tide").map((x) => x.meta).slice(0, 3)));
  const far = all.filter((x) => !x.seen && /^zz/.test(x.name)); check("those out of sight wait", far.length > 25, `${far.length} still under their file's name, ${seen.length} in sight`);
  console.log("PAGE engines before the rest", engines()); await sleep(7000); const rest = engines();
  // Scrolled to the end, and a project opened in the middle of it.
  await p.evaluate(() => [...document.querySelectorAll("li")].at(-1).scrollIntoView()); await sleep(2500); const busy = engines(); check("an engine of its own is at it", busy === rest + 1, `${rest} then ${busy}`); await shot("end-at-it");
  const same = (when) => { const was = JSON.parse(fs.readFileSync("C:/in/sums.json")), now = sums(), changed = Object.keys(was).filter((f) => was[f] !== now[f]); check(`no project file was changed ${when}`, !changed.length && files().length === Object.keys(was).length, changed.join(", ")); }; await calm(100000); all = await cards(); const end = all.filter((x) => x.seen); check("all in sight at the end have a picture", end.length > 10 && end.every((x) => x.img), `${end.filter((x) => x.img).length} of ${end.length}`); await shot("end"); same("by the looks");
  // Again at it when one is opened: in the middle, where nothing was looked at yet.
  await p.evaluate(() => [...document.querySelectorAll("li")].at(25).scrollIntoView()); await sleep(900); const mid = engines();
  await p.evaluate(() => scrollTo(0, 0)); await p.evaluate(() => document.querySelector("section [class*=heroStill]").scrollIntoView()); const o = Date.now(); await p.getByRole("button", { name: "Continue" }).click(); await p.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60000 }); console.log("PAGE opened after", Date.now() - o, "ms, with", mid, "engines at it"); await sleep(4000); await shot("opened");
  // The app again: all it knew is there at once.
  execSync("taskkill /IM tomada-desktop.exe /F"); await sleep(3000); fs.writeFileSync("C:/in/again", "x");
}
console.log(bad ? `${bad} WRONG` : "ALL GOOD"); process.exit(bad ? 1 : 0);
