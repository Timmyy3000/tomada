// The question before a newer Codex, and a chat whose Codex crashed, in the built app (Windows), with a stand-in for
// Codex that calls itself 0.181 and writes down what it is asked. Nothing real is started, no account is needed.
// Usage: node scripts/try-codex.mjs <folder of the app> <folder for pictures>
// The page must be reachable on port 9448 (WebView2's --remote-debugging-port, see installer.yml).
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { createRequire } from "node:module";
const { chromium } = createRequire("C:/in/x.js")("playwright-core");

const [app, out] = process.argv.slice(2).map((p) => resolve(p));
mkdirSync(out, { recursive: true });
const work = mkdtempSync(join(tmpdir(), "tomada-try-"));
const [films, bin, home, asked] = ["films", "bin", "home", "asked.txt"].map((n) => join(work, n));
for (const d of [films, bin, home]) mkdirSync(d);
writeFileSync(asked, "");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

writeFileSync(join(bin, "codex.cmd"), `@"${process.execPath}" "%~dp0codex.mjs" %*\r\n`);
writeFileSync(
  join(bin, "codex.mjs"),
  `import { appendFileSync } from "node:fs"; import { createInterface } from "node:readline";
if (process.argv[2] === "login") process.exit(0);
if (process.argv[2] !== "app-server") { console.log("codex-cli 0.181.0"); process.exit(0); }
const out = (m) => process.stdout.write(JSON.stringify(m) + "\\n"), id = "thread-1", rules = { sandbox: { type: "readOnly", networkAccess: false }, approvalPolicy: "on-request" };
let off = [], turn = 0;
const answer = {
  initialize: () => ({ userAgent: "tomada/0.181.0 (Windows 10.0; x86_64) (tomada; 0)" }),
  "config/read": () => ({ config: { mcp_servers: { theirs: { command: "x" } } }, origins: {} }),
  "model/list": () => ({ data: [{ model: "stand-in", displayName: "Stand-in", hidden: false, isDefault: true, supportedReasoningEfforts: [], defaultReasoningEffort: "medium" }], nextCursor: null }),
  // In a thread, what was turned off is off; before it, something nobody knows is on.
  "experimentalFeature/list": (p) => ({ data: p.threadId ? off.map((name) => ({ name, enabled: false })) : [{ name: "read_everything", enabled: true }], nextCursor: null }),
  "mcpServerStatus/list": () => ({ data: [{ name: "theirs", runtimeStatus: "disabled" }], nextCursor: null }),
  "thread/start": (p) => ((off = locked(p)), { thread: { id }, ...rules }),
  "thread/resume": (p) => ((off = locked(p)), { thread: { id }, ...rules }),
  "turn/start": () => ({ turn: { id: "turn-" + ++turn } }),
};
const locked = (p) => Object.keys(p.config).filter((k) => k.startsWith("features.") && p.config[k] === false).map((k) => k.slice(9));
createInterface({ input: process.stdin }).on("line", (l) => {
  const m = JSON.parse(l);
  if (!m.method || m.id === undefined) return;
  const text = m.params?.input?.[0]?.text ?? "";
  appendFileSync(${JSON.stringify(asked)}, m.method + (m.method.startsWith("thread/") && locked(m.params).includes("read_everything") ? " read_everything off" : "") + (text ? " " + text.split("\\n")[0] : "") + "\\n");
  if (!answer[m.method]) return out({ id: m.id, error: { code: -32601, message: "unknown" } });
  out({ id: m.id, result: answer[m.method](m.params) });
  if (m.method !== "turn/start") return;
  const on = { threadId: id, turnId: "turn-" + turn };
  out({ method: "item/agentMessage/delta", params: { ...on, itemId: "m", delta: "Answer to: " + text.split("\\n")[0] } });
  if (/crash/.test(text)) return setTimeout(() => process.exit(1), 300);
  out({ method: "turn/completed", params: { threadId: id, turn: { id: "turn-" + turn, status: "completed", error: null } } });
});`,
);

// A film to chat about, made by the app's own engine.
const engine = spawn(join(app, "tomada-mcp.exe"), ["--no-app", "--root", films], { env: { ...process.env, TOMADA_HOME: home, PATH: `${app};${process.env.PATH}` }, stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
const answers = new Map();
createInterface({ input: engine.stdout }).on("line", (l) => ((m) => answers.get(m.id)?.(m))(JSON.parse(l)));
const rpc = (id, method, params) => new Promise((r) => (answers.set(id, r), engine.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`)));
await rpc(1, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "try", version: "1" } });
engine.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
const made = await rpc(2, "tools/call", { name: "project_create", arguments: { project: "Card.toma", width: 1280, height: 720, frame_rate: 30 } });
if (made.error || made.result?.isError) throw new Error(`no film: ${JSON.stringify(made).slice(0, 400)}`);
engine.stdin.end();
engine.kill();

let failed = 0, pictures = 0, browser, page;
const check = (what, ok, more = "") => (console.log(ok ? "ok   " : "FAIL ", what, ok ? "" : more), ok || failed++);
const shot = async (name) => { const c = await page.context().newCDPSession(page); await c.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 2, mobile: false }); await sleep(900); writeFileSync(join(out, `newer-${++pictures}-${name}.png`), Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64")); };
const env = { ...process.env, TOMADA_HOME: home, WEBVIEW2_USER_DATA_FOLDER: join(work, "profile"), PATH: `${bin};${process.env.PATH}` };
async function start() {
  spawn(join(app, "tomada-desktop.exe"), [join(films, "Card.toma")], { env, detached: true, stdio: "ignore" }).unref();
  browser = page = null;
  for (let i = 0; i < 150 && !browser; i++) browser = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(400));
  for (let i = 0; i < 100 && !page; i++) (page = browser.contexts()[0].pages().find((p) => /tauri/.test(p.url()) && !/preview\.html/.test(p.url()))) ?? (await sleep(300));
  page.setDefaultTimeout(20_000);
  await page.getByRole("menubar", { name: "Editor" }).waitFor({ timeout: 60_000 });
}
async function end() {
  await browser?.close().catch(() => {});
  // Asked to close first, so that what it keeps is written.
  spawnSync("taskkill", ["/im", "tomada-desktop.exe"], { stdio: "ignore" });
  await sleep(4000);
  spawnSync("taskkill", ["/im", "tomada-desktop.exe", "/f", "/t"], { stdio: "ignore" });
  await sleep(1500);
}
const button = (name) => page.getByRole("button", { name, exact: true });
const thread = () => page.getByTestId("agent-thread");
const says = (text, timeout = 30_000) => thread().getByText(text).last().waitFor({ timeout }).then(() => true, () => false);
const card = () => thread().getByRole("group", { name: "Try Codex 0.181?" }).last();
async function send(text) {
  writeFileSync(asked, "");
  await page.getByRole("textbox", { name: "Request" }).fill(text);
  await button("Send").click();
}
const heard = () => readFileSync(asked, "utf8").trim().split("\n");
const whole = async () => `${(await thread().innerText()).replace(/\s+/g, " ").slice(-400)} | asked: ${heard().join(", ")}`;

try {
  await start();
  await page.keyboard.press("Control+Comma");
  await page.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click();
  await button("Connect Codex").click();
  await sleep(3000);
  await page.keyboard.press("Escape");

  await send("Cut the first two seconds.");
  check("it asks before a newer Codex", await card().waitFor({ timeout: 60_000 }).then(() => true, () => false), await whole());
  check("and says what could happen", /read files outside this film, or send them out/.test(await card().innerText()), await whole());
  await shot("question");
  await button("Decline").click();
  check("a no says that nothing was sent", await says(/Nothing was sent to Codex 0\.181/), await whole());
  check("and nothing was, not even a chat begun", !heard().some((m) => /^(thread|turn)\//.test(m)), heard().join(", "));
  await shot("declined");

  await send("Second request");
  await card().getByRole("button", { name: "Allow", exact: true }).click();
  check("a yes goes on", await says("Answer to: Second request"), await whole());
  check("with what nobody knows turned off", heard().some((m) => /^thread\/start read_everything off/.test(m)), heard().join(", "));
  await shot("allowed");

  await send("Please crash");
  check("a crash is said", await says(/Couldn’t finish/), await whole());
  await sleep(1000);
  await send("After the crash");
  check("the next request goes on after a crash", await says("Answer to: After the crash"), await whole());
  check("in the same conversation, sent once", heard().filter((m) => m.startsWith("thread/resume")).length === 1 && heard().filter((m) => m.startsWith("turn/start")).length === 1, heard().join(", "));
  await shot("after-the-crash");

  await end();
  await start();
  await sleep(3000);
  await send("After a restart");
  check("after a restart it answers", await says("Answer to: After a restart"), await whole());
  check("and doesn't ask again", (await thread().getByText("Try Codex").count()) === 0, await whole());
  await shot("after-a-restart");
} catch (e) {
  check("it ran to its end", false, `${e.stack} ${existsSync(asked) ? heard().join(", ") : ""}`);
  await shot("broke-off").catch(() => {});
}
await end();
process.exit(failed ? 1 : 0);
