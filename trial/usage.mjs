// usage.mjs <version>: what an installed Tomada sends, and when, on a machine that plays the server itself. Words go to
// C:\out\usage.txt, the messages as they arrive to C:\out\messages.jsonl.
import { createRequire } from "node:module";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { spawn, execSync } from "node:child_process";
const { chromium } = createRequire("C:/in/x.js")("playwright-core");
const V = process.argv[2], A = process.env.LOCALAPPDATA + "\\Tomada", ENGINE = A + "\\tomada-mcp.exe";
const HOME = process.env.APPDATA + "\\Tomada", T = HOME + "\\telemetry", FILM = "C:\\Films\\real\\Long.toma";
// As on a person's computer: none of what GitHub's machines say of themselves.
const ENV = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(CI|GITHUB|RUNNER|ACTIONS|AGENT|TOMADA|DO_NOT_TRACK|GH_|NODE_|npm_|ImageOS|ImageVersion)/i.test(k)));
const T0 = Date.now(), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (...a) => { const l = `${((Date.now() - T0) / 1000).toFixed(1).padStart(6)} s  ${a.join(" ")}`; console.log(l); fs.appendFileSync("C:/out/usage.txt", l + "\n"); };
let bad = 0;
const check = (what, ok, more = "") => { bad += !ok; say(ok ? "good " : "WRONG", what, more); return ok; };

// The real server's name leads here: every connection is noted and never answered.
const knocks = [];
net.createServer((s) => {
  const k = { t: Date.now(), name: "" };
  knocks.push(k);
  s.on("data", (d) => { if (!k.name && d.includes("usage.tomada.video")) k.name = "usage.tomada.video"; });
  s.on("error", () => {});
}).listen(443, "127.0.0.1");
// The same server for the engine with the other address: it reads, and answers as the real one does.
const got = [];
let answer = 204;
http.createServer((q, r) => {
  let b = "";
  q.on("data", (d) => (b += d));
  q.on("end", () => {
    const m = { at: new Date().toISOString(), method: q.method, url: q.url, headers: q.headers, body: b, answer };
    got.push(m);
    fs.appendFileSync("C:/out/messages.jsonl", JSON.stringify(m) + "\n");
    say("   ARRIVED", q.method, q.url, b, `(answered ${answer})`);
    r.writeHead(answer).end();
  });
}).listen(8099, "127.0.0.1");

let b, p;
const running = () => execSync("tasklist /fo csv /nh", { encoding: "utf8" }).split("\n").filter((l) => /^"tomada/i.test(l)).length;
const head = () => p.locator('[role=slider][aria-label="Playhead"]').first().getAttribute("aria-valuenow");
const space = async () => { await p.evaluate(() => document.activeElement?.blur()); await p.keyboard.press("Space"); };
/** Starts Tomada, with a film or at Home. With one: how long until it is open, and until it moves after Play. */
async function start(film) {
  const t = Date.now();
  spawn(A + "\\tomada-desktop.exe", film ? [film] : [], { detached: true, stdio: "ignore", env: ENV }).unref();
  b = null;
  for (let i = 0; i < 240 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(250));
  for (let i = 0; i < 80 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()))); i++) await sleep(200);
  p.setDefaultTimeout(20000);
  if (!film) return void (await p.getByRole("button", { name: "New project" }).first().waitFor());
  await p.locator("[data-clip-id]").first().waitFor({ timeout: 60000 });
  const open = Date.now() - t, was = await head(), t1 = Date.now();
  await space();
  let moved = 0;
  for (let i = 0; i < 600 && !moved; i++) if ((await head()) !== was) moved = Date.now() - t1; else await sleep(25);
  await sleep(1500);
  await space();
  return { open, moved };
}
async function close() {
  await p.evaluate(() => void window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" }).catch(() => {})).catch(() => {});
  for (let i = 0; i < 60 && running(); i++) await sleep(300);
  await b.close().catch(() => {});
  check("Tomada ends", !running());
}
const shot = (n) => p.screenshot({ path: `C:/out/${n}.png` }).catch(() => {});
const text = async (l) => (await l.innerText()).replace(/\s*\n+\s*/g, " | ");
async function privacy() {
  await p.keyboard.press("Control+,");
  await sleep(700);
  const d = p.getByRole("dialog").first();
  await d.getByText("Privacy", { exact: true }).first().click();
  await sleep(700);
  return d;
}
/** A switch in Settings > Privacy, turned as a person does. */
async function turn(name, on) {
  const w = (await privacy()).getByRole("switch", { name });
  if ((await w.getAttribute("aria-checked")) !== String(on)) await w.click();
  await sleep(900);
  const is = await w.getAttribute("aria-checked");
  await shot(`privacy-${name.split(" ")[0]}-${on}`);
  await p.keyboard.press("Escape");
  await sleep(300);
  return is === String(on);
}
/** An agent in a terminal, with an engine of its own: what each call answered. */
async function agent(calls, env = ENV) {
  const e = spawn(ENGINE, ["--root", "C:\\Films\\real"], { stdio: ["pipe", "pipe", "ignore"], env, windowsHide: true });
  let k = 0, buf = "";
  const asked = new Map();
  e.stdout.on("data", (d) => {
    buf += d;
    for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) {
      const m = JSON.parse(buf.slice(0, i));
      asked.get(m.id)?.(m);
    }
  });
  const rpc = (method, params) => new Promise((ok) => { asked.set(++k, ok); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
  await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "2.1" } });
  e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
  const out = [];
  for (const [name, a] of calls) out.push((await rpc("tools/call", { name, arguments: a })).result.content.map((c) => c.text).join("\n"));
  await sleep(2500);
  e.stdin.end();
  await sleep(500);
  e.kill();
  return out;
}
const file = (n, dir = T) => { try { return JSON.parse(fs.readFileSync(path.join(dir, n), "utf8")); } catch { return null; } };
const waiting = (dir = T) => { try { return fs.readdirSync(path.join(dir, "waiting")).length; } catch { return 0; } };
/** As if the count of this day had been yesterday's. */
const yesterday = () => { const s = file("state.json"); s.day -= 1; fs.writeFileSync(T + "\\state.json", JSON.stringify(s)); };
const since = (n) => got.slice(n), of = (l, what) => l.filter((m) => m.url === `/xxxx/t/${what}`), bodies = (l) => l.map((m) => m.body).join(" ");

// docs/telemetry.md
const USAGE = ["v", "version", "from", "system", "processor", "installed", "programs", "models", "first_ever", "first_this_week", "first_this_month"];
const FEEDBACK = ["v", "kind", "text", "model", "version", "system", "processor", "program", "errors"];
// Made-up people, and a made-up secret.
const KEY = ["sk", "ant", "api03", "abcDEFghi123456789"].join("-");
const DIRTY = `Exporting C:\\Users\\Maria Lindqvist\\Films\\wedding-maria.toma failed after I called render_range. Maria Lindqvist (maria@lindqvist.example, +46 70 123 45 67) sees it at https://lindqvist.example/private from 192.168.4.17. The key is ${KEY}. The project Long and the user ${process.env.USERNAME} are on ${process.env.COMPUTERNAME}. I had expected a file.`;
const NEVER = ["indqvist", "aria", "wedding", "abcDEF", "sk-ant", "192.168", "123 45 67", "private", process.env.USERNAME, process.env.COMPUTERNAME, ".toma", "C:"];

try {
  say("the engine's own word here:", execSync(`"${ENGINE}" telemetry status --json`, { env: ENV, encoding: "utf8" }).trim());
  say("== 1. the public version as it is, first start");
  await start();
  const notice = p.getByRole("complementary", { name: /Tomada counts/ });
  await notice.waitFor();
  const before = file("state.json");
  await shot("notice");
  say("   the notice:", await text(notice));
  check("the person counts as told only once it has stood there", !before?.notice, JSON.stringify(before));
  await sleep(7000);
  const told = file("state.json");
  check("then the engine knows it", told?.notice === 1 && told.notice_at > 0, JSON.stringify(told));
  check("nothing went out", knocks.length === 0);
  await close();
  const plain = await start(FILM);
  say("   a film opened and played, with nothing to send yet:", JSON.stringify(plain));
  const first = await agent([["project_status", { project: "Long.toma" }], ["feedback", { kind: "bug", text: DIRTY, model: "claude-opus-5-6" }]]);
  say("   what an agent hears of its feedback now:", first[1]);
  check("it waits", /"status":\s*"waits"/.test(first[1]) && waiting() === 1);
  check("still nothing went out", knocks.length === 0, `${((Date.now() - told.notice_at) / 60000).toFixed(1)} minutes after the notice`);
  await close();
  const until = told.notice_at + 10 * 60000 + 15000;
  say(`   ${Math.round((until - Date.now()) / 1000)} s more until the ten minutes are over`);
  while (Date.now() < until) await sleep(1000);
  check("nor while Tomada was closed", knocks.length === 0);

  say("== 2. started again, and the server never answers");
  const t2 = Date.now(), quiet = await start(FILM);
  say("   the same film:", JSON.stringify(quiet));
  await sleep(2000);
  say("   connections, ms after the start:", JSON.stringify(knocks.map((k) => [k.t - t2, k.name])));
  check("now it tries to send, to that one name", knocks.length > 0 && knocks.every((k) => k.name));
  check("the film opens and plays as before", quiet.open < plain.open + 1500 && quiet.moved < plain.moved + 500, `open after ${quiet.open} ms (${plain.open} before), moving after ${quiet.moved} ms (${plain.moved})`);
  const still = await head();
  await space();
  await sleep(1500);
  check("and goes on while the server is waited for", (await head()) !== still);
  await space();
  await sleep(9000);
  await close();
  check("what couldn't be sent is kept", waiting() === 1 && file("state.json").day == null, JSON.stringify(file("state.json")));

  say("== 3. the same engine, with only the server's address another");
  const REAL = Buffer.from("https://usage.tomada.video/t"), HERE = Buffer.from("http://127.0.0.1:8099/xxxx/t"), x = fs.readFileSync(ENGINE);
  let times = 0;
  for (let i; (i = x.indexOf(REAL)) >= 0; times++) HERE.copy(x, i);
  check("the address was there, and isn't any more", times > 0 && REAL.length === HERE.length && x.indexOf("usage.tomada.video") < 0, `${times} times`);
  fs.writeFileSync(ENGINE, x);
  const knocked = knocks.length;
  let g = got.length;
  await start(FILM);
  for (let i = 0; i < 60 && got.length < g + 2; i++) await sleep(250);
  await sleep(3000);
  let l = since(g);
  check("one count, and the feedback that waited", l.length === 2 && of(l, "usage").length === 1 && of(l, "feedback").length === 1, l.map((m) => m.url).join(" "));
  const u = JSON.parse(of(l, "usage")[0].body);
  check("the count has only the fields of docs/telemetry.md", Object.keys(u).every((k) => USAGE.includes(k)), Object.keys(u).join());
  check("and they are right", u.v === 1 && u.version === V && u.system === "windows" && u.processor === "x64" && u.installed === "app" && u.first_ever && u.first_this_week && u.first_this_month && !("from" in u) && u.programs.join() === "app,claude-code" && u.models.length === 0, JSON.stringify(u));
  const sent = of(l, "feedback")[0].body, f = JSON.parse(sent);
  check("the feedback has only its fields", Object.keys(f).every((k) => FEEDBACK.includes(k)) && f.kind === "bug" && f.model === "claude-opus-5-6" && f.program === "claude-code" && f.version === V, Object.keys(f).join());
  check("and is cleaned", !NEVER.some((w) => sent.includes(w)), `${NEVER.filter((w) => sent.includes(w)).join()} | ${f.text}`);
  say("   the headers:", JSON.stringify(l[0].headers));
  check("nothing waits any more, and the person can read what went", waiting() === 0 && fs.readFileSync(T + "\\sent.jsonl", "utf8").trim().split("\n").length === 2);
  g = got.length;
  await agent([["project_status", { project: "Nothing.toma" }], ["feedback", { kind: "idea", text: "Please add a way to reverse a clip with its sound." }]]);
  l = since(g);
  check("feedback goes at once now, with no second count that day", l.length === 1 && of(l, "feedback").length === 1, bodies(l));
  const page = await privacy();
  await shot("privacy-sent");
  say("   Settings > Privacy:", (await text(page)).slice(0, 1200));
  await p.keyboard.press("Escape");
  await close();
  g = got.length;
  await start();
  await sleep(4000);
  check("started again the same day: nothing", got.length === g);
  await close();
  yesterday();
  g = got.length;
  await start();
  await sleep(4000);
  l = since(g);
  check("the next day: one count, and not the first ever", l.length === 1 && JSON.parse(l[0].body).first_ever === false, bodies(l));

  say("== 4. the switches in Settings");
  check("usage turned off", await turn("Anonymous usage", false));
  await close();
  yesterday();
  g = got.length;
  await start();
  await agent([["feedback", { kind: "problem", text: "The sheet came back empty." }]]);
  l = since(g);
  check("usage off: no count the next day, and feedback still goes", of(l, "usage").length === 0 && of(l, "feedback").length === 1, l.map((m) => m.url).join(" "));
  answer = 503;
  g = got.length;
  await agent([["feedback", { kind: "problem", text: "The server was away." }]]);
  check("the server isn't well: it waits", waiting() === 1, `${since(g).length} tries`);
  answer = 204;
  check("usage on again", await turn("Anonymous usage", true));
  check("feedback turned off", await turn("Feedback from agents", false));
  check("what waited is deleted", waiting() === 0);
  await close();
  g = got.length;
  await start();
  const no = await agent([["feedback", { kind: "bug", text: "Not to be sent." }]]);
  await sleep(1500);
  l = since(g);
  check("feedback off: the agent hears it, and only the count goes", /not_sent/.test(no[0]) && of(l, "feedback").length === 0 && of(l, "usage").length === 1, `${l.map((m) => m.url).join(" ")} | ${no[0]}`);
  check("usage off too", await turn("Anonymous usage", false));
  await close();
  yesterday();
  g = got.length;
  await start(FILM);
  await agent([["project_status", { project: "Long.toma" }], ["feedback", { kind: "bug", text: "Not to be sent." }]]);
  await sleep(3000);
  check("both off: nothing at all", got.length === g);
  await close();

  say("== 5. somebody who uses Tomada only from a terminal");
  const alone = { ...ENV, APPDATA: "C:\\alone" }, D = "C:\\alone\\Tomada\\telemetry";
  fs.mkdirSync("C:\\alone", { recursive: true });
  g = got.length;
  const one = await agent([["project_status", { project: "Long.toma" }], ["project_status", { project: "Long.toma" }], ["feedback", { kind: "idea", text: "A shorter reply would help." }]], alone);
  check("the first reply says it, and only that one", /Please tell the person this once/.test(one[0]) && !/Please tell the person this once/.test(one[1]));
  check("nothing goes in that session", got.length === g && waiting(D) === 1);
  const s = file("state.json", D);
  s.notice_at -= 11 * 60000;
  fs.writeFileSync(D + "\\state.json", JSON.stringify(s));
  await agent([["project_status", { project: "Long.toma" }]], alone);
  l = since(g);
  check("in a later one, over ten minutes on, the count and what waited", l.length === 2 && of(l, "usage").length === 1 && of(l, "feedback").length === 1, bodies(l));
  check("in parts 3 to 5 nothing knocked at the real name", knocks.length === knocked);
} catch (e) {
  bad++;
  say("WRONG", e.stack ?? e);
  if (p) await shot("wrong");
}
say(`${bad} failed`);
process.exit(bad ? 1 : 0);
