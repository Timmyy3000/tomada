// walk.mjs <part>: the steps of the "Get started" page in the installed app (Windows), with a picture of each, and where the marked buttons are.
import { createRequire } from "node:module";
import fs from "node:fs";
import { spawn, spawnSync } from "node:child_process";
const { chromium } = createRequire("C:/in/x.js")("playwright-core");
const [part] = process.argv.slice(2), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let b, p, c; const boxes = {};
for (let i = 0; i < 120 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(500));
for (let i = 0; i < 60 && !(p = b?.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(300);
p.setDefaultTimeout(15000); c = await p.context().newCDPSession(p);
const sharp = () => c.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 2, mobile: false });
// marks: name -> locator. Written in pixels of the picture (twice the page's).
const shot = async (n, marks = {}) => {
  boxes[`${part}-${n}`] = {};
  for (const [k, l] of Object.entries(marks)) { const r = await l.boundingBox({ timeout: 3000 }).catch(() => null); boxes[`${part}-${n}`][k] = r && [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 2)); }
  fs.writeFileSync(`C:/out/${part}-${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64")); console.log("shot", n, JSON.stringify(boxes[`${part}-${n}`]));
};
const words = async (l) => (await (l ?? p.locator("body")).innerText()).replace(/\s*\n+\s*/g, " | ");
const file = (f, ...a) => console.log(spawnSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", f, ...a], { encoding: "utf8", timeout: 400000 }).stdout);
const ps = (t) => { fs.writeFileSync("C:/out/s.ps1", ". .\\try\\common.ps1; " + t); file("C:/out/s.ps1"); };
const step = async (n, f) => { try { await f(); } catch (e) { console.log("FAILED", n, e.message.split("\n").slice(0, 3).join(" ")); await shot("failed-" + n).catch(() => {}); } };
const btn = (name) => p.getByRole("button", { name, exact: true });
const dialog = () => p.getByRole("dialog").last();
const settings = async (tab) => { await p.keyboard.press("Control+Comma"); await sleep(1200); await p.getByRole("dialog").getByRole("button", { name: tab, exact: true }).click(); await sleep(3500); };
const at = async (s) => { await p.locator('[role=slider][aria-label="Playhead"]').first().focus(); await p.keyboard.press("Home"); for (let i = 0; i < s; i++) await p.keyboard.press("PageUp"); await p.evaluate(() => document.activeElement?.blur()); await sleep(1200); };
const heading = (name, timeout = 60000) => p.getByRole("heading", { name }).waitFor({ timeout });
const clip = (i) => p.locator("[data-clip-id]").nth(i);
await sleep(5000);
// What Tomada counts, said at the foot of its first page until OK.
const band = p.getByRole("complementary", { name: /Tomada counts/ }), read = async () => { if (await band.count()) { console.log("BAND", await words(band)); await band.getByRole("button", { name: "OK" }).click(); await sleep(600); } else console.log("NO BAND"); };
if (part !== "hand") await read();

if (part === "hand") {
  await sharp(); await sleep(1500); await shot("first", { files: btn("Choose files"), setup: btn("Set up"), help: btn("Help"), band }); console.log(await words()); await read(); await shot("first-read", { files: btn("Choose files"), setup: btn("Set up") });
  await c.send("Emulation.clearDeviceMetricsOverride");
  await step("drag", async () => { file("try/drag.ps1"); await sleep(7000); });
  await sharp(); await sleep(2000); await shot("editor", { setup: btn("Set up the chat") }); console.log(await words());
  await step("split", async () => {
    await at(3); await shot("playhead", { times: p.locator('[role=slider][aria-label="Playhead"]').first() });
    const r = await clip(0).boundingBox(); console.log("CLIP", JSON.stringify(r));
    await p.mouse.click(r.x + r.width * 0.6, r.y + r.height / 2, { button: "right" }); await sleep(800); await shot("menu", { split: p.getByRole("menuitem", { name: /Split at playhead/ }) });
    await p.getByRole("menuitem", { name: /Split at playhead/ }).click(); await sleep(1500);
    const rows = await p.locator("[data-clip-id]").evaluateAll((l) => l.map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })), y = Math.min(...rows.map((x) => x[1])), m = rows.filter((x) => Math.abs(x[1] - y) < 4).sort((a, z) => a[0] - z[0])[1];
    await p.mouse.click(m[0] + m[2] * 0.4, m[1] + m[3] / 2); await sleep(700); await p.mouse.click(m[0] + m[2] * 0.4, m[1] + m[3] / 2, { button: "right" }); await sleep(800); await shot("delete-menu", { gap: p.getByRole("menuitem", { name: /Delete, close the gap/ }) });
    await p.getByRole("menuitem", { name: /Delete, close the gap/ }).click(); await sleep(1500); await shot("deleted");
  });
  await step("play", async () => { await at(0); await btn("Play").first().click(); await sleep(2300); await shot("playing", { float: btn("Floating preview") }); await p.keyboard.press("Space"); await sleep(600); });
  await step("export", async () => {
    await btn("Export").first().click(); await sleep(2000); await shot("export", { dialog: dialog(), go: p.getByRole("button", { name: /^Export video/ }).last() }); console.log("EXPORT", await words(dialog()));
    await p.getByRole("button", { name: /^Export video/ }).last().click();
    await p.getByText("Exported", { exact: true }).waitFor({ timeout: 120000 }); await sleep(1000); await shot("exported", { show: btn("Show in folder"), dialog: dialog() }); console.log("DONE", await words(dialog()));
    await btn("Show in folder").click(); await sleep(5000); ps("Shot 'hand-folder'; Get-ChildItem $env:USERPROFILE\\Documents\\Tomada -Recurse -File | % { $_.FullName.Substring($env:USERPROFILE.Length) + ' ' + $_.Length }");
  });
  await step("general", async () => { await p.keyboard.press("Escape"); await sleep(500); await settings("General"); await shot("general", { dialog: dialog(), live: p.getByRole("switch", { name: "Live preview" }) }); console.log("GENERAL", await words(dialog())); await p.keyboard.press("Escape"); });
  await step("help", async () => { await p.getByRole("button", { name: /^Pier/ }).first().click(); await sleep(700); await p.getByRole("menuitem", { name: /^Help/ }).first().click(); await sleep(800); await shot("help", { chat: p.getByRole("menuitem", { name: "Set up the chat" }) }); console.log("HELP", await words(p.getByRole("menu").first())); });
}

if (part === "claude" || part === "codex") {
  const who = part, name = { claude: "Claude", codex: "Codex" }[who], program = { claude: "Claude Code", codex: "Codex" }[who], account = { claude: "Claude", codex: "ChatGPT" }[who];
  const exe = who === "claude" ? `${process.env.USERPROFILE}\\.local\\bin\\claude.exe` : `${process.env.LOCALAPPDATA}\\Programs\\OpenAI\\Codex\\bin\\codex.exe`;
  await sharp(); await sleep(1200);
  await step("missing", async () => { await settings("Chat"); await shot("not-installed", { dialog: dialog(), setup: btn("Set up the chat").last() }); console.log("SETTINGS", await words(dialog())); await p.keyboard.press("Escape"); await sleep(600); });
  await step("choose", async () => { await btn("Set up").click(); await sleep(1800); await p.getByRole("radio", { name: new RegExp("^" + name) }).check(); await sleep(400); await shot("choose", { dialog: dialog(), go: btn("Continue") }); console.log("CHOOSE", await words(dialog())); await btn("Continue").click(); });
  await step("install", async () => {
    await heading(`Install ${program}`); await sleep(2500); await shot("install", { dialog: dialog(), copy: btn("Copy") }); console.log("INSTALL", await words(dialog()));
    await p.getByText("Not there yet.").waitFor({ timeout: 150000 }); await sleep(500); await shot("install-slow", { dialog: dialog() }); console.log("SLOW", await words(dialog()));
    await btn("Copy").click(); await sleep(800); const t = Date.now(); file("try/person.ps1", who, "install"); console.log("INSTALLED after", Date.now() - t, fs.existsSync(exe));
    await heading(`Sign in to ${account}`); await sleep(3000); await shot("sign", { dialog: dialog(), copy: btn("Copy") }); console.log("SIGN", await words(dialog()));
  });
  await step("sign", async () => {
    await btn("Copy").click(); await sleep(800); file("try/person.ps1", who, "sign");
    await p.getByText("Not signed in yet.").waitFor({ timeout: 150000 }); await sleep(500); await shot("sign-slow", { dialog: dialog() }); console.log("SLOW", await words(dialog()));
  });
  await step("ready", async () => {
    // A stand-in that says it is signed in: nobody signs in here.
    spawnSync("taskkill", ["/im", `${who}.exe`, "/f"]); await sleep(1500);
    const kept = exe.replace(/[^\\]+$/, "kept.exe"), stand = exe.replace(/exe$/, "cmd"); fs.renameSync(exe, kept); fs.writeFileSync(stand, `@rem "%~dp0kept.exe"\r\n@if "%1"=="--version" echo 2.1.358 (Claude Code)\r\n@exit /b 0\r\n`);
    await heading("The chat is ready"); await sleep(1000); await shot("ready", { dialog: dialog(), done: btn("Done") }); console.log("READY", await words(dialog()));
    await btn("Done").click(); await sleep(1500); await settings("Chat"); await shot("connected", { dialog: dialog() }); console.log("SETTINGS", await words(dialog()));
    await btn(`Disconnect ${program}`).click(); await sleep(2500); await shot("connect", { dialog: dialog(), connect: btn(`Connect ${program}`) }); console.log("SETTINGS", await words(dialog()));
  });
}

const connect = async () => { await settings("Chat"); await btn("Connect Claude Code").click(); await sleep(4000); await p.keyboard.press("Escape"); await sleep(5000); await p.getByRole("tab", { name: "Chat" }).first().click(); await sleep(1500); };
const panel = () => p.locator("aside[aria-label='Right panels']");
const request = () => p.getByRole("textbox", { name: "Request" });

if (part === "chat" || part === "talk") {
  await sleep(4000); await sharp(); await sleep(1500);
  await step("connect", connect);
  const turns = JSON.parse(fs.readFileSync(part === "chat" ? "try/old-turns.json" : "try/turns.json", "utf8"));
  for (const [i, t] of turns.entries()) await step("turn" + (i + 1), async () => {
    const t0 = Date.now(); await request().click(); await p.keyboard.insertText(t.ask); await sleep(800); if (part === "chat" && i === 0) await shot("typed", { send: btn("Send"), panel: panel() }); await p.keyboard.press("Enter");
    const end = t.say.replace(/[*|`]/g, "").trim().split("\n").at(-1).slice(-30);
    for (let k = 0; k < 900 && !(await words(panel())).includes(end); k++) await sleep(300);
    await sleep(3500); if (part === "chat" && i === 2) await at(3); if (part === "chat" && i === 3) await at(3); if (i === 5) await at(13);
    await shot("turn" + (i + 1), { panel: panel() }); console.log("TURN", i + 1, Math.round((Date.now() - t0) / 1000), "s", (await words(panel())).slice(-400), "| film", (await words()).match(/\/ ?\|? ?\d+:\d\d/)?.[0]);
    if (part === "talk" && i === 1) for (const up of [500, 1000, 1500]) { await panel().getByText(t.ask).last().evaluate((e, up) => { let x = e; while (x && !(x.scrollHeight > x.clientHeight + 50 && /auto|scroll/.test(getComputedStyle(x).overflowY))) x = x.parentElement; if (up === 500) e.scrollIntoView({ block: "start" }); else x.scrollTop += 300; }, up); await sleep(700); await shot(`turn2-up${up}`); }
    if (part === "talk" && i === turns.length - 1) for (const s of [1, 5, 7, 9, 12]) { await at(s); await shot("captions-" + s); }
  });
}

if (part === "missing") {
  await sleep(4000); await sharp(); await sleep(1500); await shot("open", { locate: p.getByRole("button", { name: /^Locate/ }).first() });
  await step("signed-out", async () => { await connect(); await sleep(4000); await shot("signed-out", { sign: btn("Sign in to Claude Code"), panel: panel() }); console.log("CHAT", await words(panel()));
    await request().click(); await p.keyboard.insertText("Cut the first two seconds."); await p.keyboard.press("Enter"); await panel().getByText(/Couldn’t finish|Not sent/).waitFor({ timeout: 90000 }); await sleep(1200); await shot("refused", { sign: btn("Sign in"), panel: panel() }); console.log("CHAT", await words(panel())); });
}

if (part === "float") await step("float", async () => {
  await at(1); await btn("Floating preview").click(); await sleep(3000);
  fs.writeFileSync("C:/out/Shopping list.txt", "For the trip on Saturday\r\n\r\n- sandwiches\r\n- lemonade\r\n- sun cream\r\n- towels\r\n- the good camera\r\n");
  spawn("notepad.exe", ["C:\\out\\Shopping list.txt"], { detached: true, stdio: "ignore" }).unref(); await sleep(3000); file("try/hand.ps1");
});
if (part === "inset") {
  const size = (width, height = 800) => c.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
  const bar = async (n) => { for (const w of [1440, 1100, 900]) { await size(w); await sleep(900); await shot(`${n}-${w}`, { help: btn("Help"), update: p.locator("[data-update]").first() }); const r = await p.evaluate(() => { const h = document.querySelector("header"), out = []; for (const e of h.querySelectorAll("button, input")) { const b = e.getBoundingClientRect(); if (b.width) out.push([e.getAttribute("aria-label") ?? e.textContent, Math.round(b.left), Math.round(b.right)]); } return { over: h.scrollWidth > h.clientWidth, clash: out.some((a, i) => out.some((z, k) => k > i && a[1] < z[2] - 1 && z[1] < a[2] - 1)), help: document.querySelector('button[aria-label="Help"] span')?.offsetWidth, out }; }); console.log("BAR", n, w, JSON.stringify(r)); } await size(1280); await sleep(600); };
  const stand = (who) => { const dir = who === "claude" ? `${process.env.USERPROFILE}\\.local\\bin` : `${process.env.LOCALAPPDATA}\\Programs\\OpenAI\\Codex\\bin`; fs.mkdirSync(dir, { recursive: true }); fs.copyFileSync("C:/Windows/System32/where.exe", `${dir}\\kept.exe`); fs.writeFileSync(`${dir}\\${who}.cmd`, `@rem "%~dp0kept.exe"\r\n@if "%1"=="--version" echo 2.1.358 (Claude Code)\r\n@exit /b 0\r\n`); };
  const chat = async (n) => { await settings("Chat"); await sleep(1500); await shot(n, { dialog: dialog(), setup: btn("Set up the chat").last() }); console.log("SETTINGS", n, await words(dialog())); };
  const away = async () => { await p.keyboard.press("Escape"); await sleep(700); };
  await size(1280); await sleep(1000); await bar("first");
  await step("none", async () => { await chat("none"); await btn("Set up the chat").last().click(); await sleep(1800); await shot("setup-none", { dialog: dialog() }); console.log("SETUP none", await words(dialog())); await away(); await shot("back-in-settings", { dialog: dialog() }); await away(); });
  await step("one", async () => { stand("claude"); await settings("Chat"); await sleep(2500); await btn("Connect Claude Code").click(); await sleep(2500); await away(); await chat("one"); await btn("Set up the chat").last().click(); await sleep(2500); await shot("setup-one", { dialog: dialog() }); console.log("SETUP one", await words(dialog()));
    await p.getByRole("radio", { name: /^Claude/ }).check(); await btn("Continue").click(); await sleep(1500); await shot("setup-again", { dialog: dialog() }); console.log("SETUP again", await words(dialog())); await btn("Done").click(); await sleep(1200); console.log("AFTER DONE", (await words(dialog())).slice(0, 80)); await away(); });
  await step("both", async () => { stand("codex"); await settings("Chat"); await sleep(2500); await btn("Connect Codex").click(); await sleep(2500); await away(); await chat("both"); await btn("Set up the chat").last().click(); await sleep(2500); await shot("setup-both", { dialog: dialog() }); console.log("SETUP both", await words(dialog())); await away(); await away(); });
  await step("light", async () => { await settings("General"); await dialog().getByText("Light", { exact: true }).click(); await sleep(1200); await dialog().getByRole("button", { name: "Chat", exact: true }).click(); await sleep(1500); await shot("both-light", { dialog: dialog() }); await dialog().getByRole("button", { name: "General", exact: true }).click(); await dialog().getByText("Dark", { exact: true }).click(); await away(); });
  await step("update", async () => { await p.evaluate(() => localStorage.setItem("tomada.updates.last", JSON.stringify({ at: Date.now(), version: "0.9.0", says: "A made-up version, to see the button." }))); await p.reload(); await sleep(6000); await bar("update"); });
  // With projects there, the bar has the search and two more buttons.
  await step("recents", async () => { await p.getByRole("button", { name: "Choose files" }).first().waitFor(); const T = `${process.env.USERPROFILE}\\Documents\\Tomada`; fs.mkdirSync(`${T}\\media`, { recursive: true }); for (const f of ["Beach.mp4", "Pier.mp4", "Sunset.mp4", "Waves.mp4", "Music.mp3"]) fs.copyFileSync(`try/film/${f}`, `${T}\\media\\${f}`); fs.copyFileSync("try/film/By the sea.toma", `${T}\\By the sea.toma`); await p.reload(); await sleep(7000); await bar("recents"); });
}
if (part.startsWith("export")) {
  await sleep(4000); await sharp(); await sleep(1500);
  await btn("Export").first().click(); await sleep(2500); await shot("video", { dialog: dialog() });
  const place = () => dialog().evaluate((d) => { const v = d.querySelector(".visually-hidden:not([role])"), e = [...d.querySelectorAll("[title]")].find((x) => x.querySelector(".visually-hidden")); return { shown: e?.querySelector("span[aria-hidden]")?.textContent, hover: e?.title, spoken: e?.querySelector(".visually-hidden")?.textContent, cut: [...(e?.querySelectorAll("span[aria-hidden] > span") ?? [])].map((s) => s.scrollWidth > s.clientWidth) }; });
  console.log("PLACE", JSON.stringify(await place())); await p.getByRole("tab", { name: "Editable project" }).click(); await sleep(1000); await shot("copy", { dialog: dialog() }); console.log("PLACE", JSON.stringify(await place())); await p.getByRole("tab", { name: "Video" }).click();
  await p.getByRole("button", { name: /^Export video/ }).last().click(); await p.getByText("Exported", { exact: true }).waitFor({ timeout: 120000 }); ps("Get-ChildItem $env:USERPROFILE\\Documents, C:\\Films -Recurse -Filter *.mp4 -ea 0 | ? FullName -match 'exports' | % FullName");
}
if (part === "again") {
  await sleep(4000); await sharp(); await sleep(1500);
  await step("help", async () => { console.log("BUTTONS", await p.locator("header button, [role=menubar] *").evaluateAll((l) => l.slice(0, 25).map((e) => `${e.getAttribute("role") ?? e.tagName}:${e.getAttribute("aria-label") ?? e.textContent}`).join("; "))); await p.getByText("By the sea", { exact: true }).first().click(); await sleep(900); await shot("menu"); await p.getByRole("menuitem", { name: /Help/ }).first().click(); await sleep(900); await shot("help", { chat: p.getByRole("menuitem", { name: "Set up the chat" }) }); await p.getByRole("menuitem", { name: "Set up the chat" }).click(); await sleep(1500); console.log("OPENS", await words(dialog())); await p.keyboard.press("Escape"); });
  await step("connect", connect);
  for (const [i, t] of JSON.parse(fs.readFileSync("try/old-turns.json", "utf8")).slice(0, 4).entries()) await step("turn" + (i + 1), async () => {
    await request().click(); await p.keyboard.insertText(t.ask); await sleep(800); await p.keyboard.press("Enter");
    const end = t.say.replace(/[*|`]/g, "").trim().split("\n").at(-1).slice(-30); for (let k = 0; k < 300 && !(await words(panel())).includes(end); k++) await sleep(300);
    if (i < 3) return sleep(2500); await sleep(3500); await at(3); for (const s of [1, 5, 10, 20]) { await sleep(s * 1000); await shot(`turn4-${s}`); }
  });
}
fs.writeFileSync(`C:/out/${part}-boxes.json`, JSON.stringify(boxes, null, 1));
process.exit(0);
