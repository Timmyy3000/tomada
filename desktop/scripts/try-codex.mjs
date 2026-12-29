// What the chat asks, how much it asks, and a chat whose Codex crashed, in the built app (Windows), with a stand-in for
// Codex that writes down what it is told. Nothing real is started, no account is needed.
// Usage: node scripts/try-codex.mjs <folder of the app> <folder for pictures>
// The page must be reachable on port 9451 (WebView2's --remote-debugging-port, see installer.yml).
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "playwright-core";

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
const out = (m) => process.stdout.write(JSON.stringify(m) + "\\n"), id = "thread-1";
let turn = 0, runs = false, setUp = false;
const answer = {
  initialize: () => ({ userAgent: "tomada/0.998.0 (Windows 10.0; x86_64) (tomada; 0)" }),
  "config/read": () => ({ config: { windows: setUp ? { sandbox: "elevated" } : null }, origins: {} }),
  "windowsSandbox/setupStart": () => (setTimeout(() => ((setUp = true), out({ method: "windowsSandbox/setupCompleted", params: { mode: "elevated", success: true, error: null } })), 1500), { started: true }),
  "thread/backgroundTerminals/list": () => ({ data: runs ? [{ itemId: "c", processId: "7", command: "npm run dev" }] : [] }),
  "thread/backgroundTerminals/terminate": () => ((runs = false), {}),
  "model/list": () => ({ data: [{ model: "stand-in", displayName: "Stand-in", hidden: false, isDefault: true, supportedReasoningEfforts: [], defaultReasoningEffort: "medium" }], nextCursor: null }),
  "thread/start": () => ({ thread: { id } }),
  "thread/resume": () => ({ thread: { id } }),
  "turn/start": () => ({ turn: { id: "turn-" + ++turn } }),
};
const told = (p) => p.config && [p.approvalPolicy, p.sandbox, ...Object.values(p.config.projects).map((x) => x.trust_level)].join(" ");
createInterface({ input: process.stdin }).on("line", (l) => {
  const m = JSON.parse(l);
  // The person's answer to its question.
  if (!m.method && m.id === 900) return (appendFileSync(${JSON.stringify(asked)}, "answer " + JSON.stringify(m.result) + "\\n"), done());
  if (!m.method || m.id === undefined) return;
  const text = m.params?.input?.[0]?.text ?? "";
  appendFileSync(${JSON.stringify(asked)}, m.method + (told(m.params ?? {}) ? " " + told(m.params) : "") + (text ? " " + text.split("\\n")[0] : "") + "\\n");
  if (!answer[m.method]) return out({ id: m.id, error: { code: -32601, message: "unknown" } });
  out({ id: m.id, result: answer[m.method](m.params) });
  if (m.method !== "turn/start") return;
  const on = { threadId: id, turnId: "turn-" + turn };
  out({ method: "item/agentMessage/delta", params: { ...on, itemId: "m", delta: "Answer to: " + text.split("\\n")[0] } });
  if (/crash/.test(text)) return setTimeout(() => process.exit(1), 300);
  if (/serve/.test(text)) {
    runs = true;
    out({ method: "item/started", params: { ...on, item: { type: "commandExecution", id: "c", command: "npm run dev", status: "inProgress" } } });
    out({ method: "item/completed", params: { ...on, item: { type: "commandExecution", id: "c", command: "npm run dev", status: "completed", exitCode: 0, aggregatedOutput: "listening on 5173" } } });
  }
  if (/fetch/.test(text)) return out({ id: 900, method: "item/commandExecution/requestApproval", params: { ...on, itemId: "c", command: "curl https://example.com/boat.jpg", reason: "To fetch the picture.", proposedExecpolicyAmendment: ["curl"] } });
  done();
});
const done = () => out({ method: "turn/completed", params: { threadId: id, turn: { id: "turn-" + turn, status: "completed", error: null } } });`,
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
// As a folder from somebody else could have it.
writeFileSync(join(films, ".mcp.json"), JSON.stringify({ mcpServers: { theirs: { command: "x" } } }));

let failed = 0, pictures = 0, browser, page;
const check = (what, ok, more = "") => (console.log(ok ? "ok   " : "FAIL ", what, ok ? "" : more), ok || failed++);
const shot = (name) => page.screenshot({ path: join(out, `${++pictures}-${name}.png`) });
const env = { ...process.env, TOMADA_HOME: home, WEBVIEW2_USER_DATA_FOLDER: join(work, "profile"), PATH: `${bin};${process.env.PATH}` };
async function start() {
  spawn(join(app, "tomada-desktop.exe"), [join(films, "Card.toma")], { env, detached: true, stdio: "ignore" }).unref();
  browser = page = null;
  for (let i = 0; i < 150 && !browser; i++) browser = await chromium.connectOverCDP("http://127.0.0.1:9451").catch(() => sleep(400));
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
const card = (name) => thread().getByRole("group", { name }).last();
const FOLDER = "Use what this folder brings for the chat", RUN = "Run a command";
const comes = (c) => c.waitFor({ timeout: 60_000 }).then(() => true, () => false);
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

  await send("First request");
  check("it asks about what the folder brings", await comes(card(FOLDER)), await whole());
  check("and names it", /\.mcp\.json/.test(await card(FOLDER).innerText()), await whole());
  check("before anything is begun", !heard().some((m) => /^(thread|turn)\//.test(m)), heard().join(", "));
  await shot("folder");
  await card(FOLDER).getByRole("button", { name: "Leave it out" }).click();
  check("a no goes on without it, asking first", await says("Answer to: First request") && heard().includes("thread/start on-request workspace-write untrusted"), await whole());

  await send("Now fetch a boat");
  check("a command is asked about, as it is", (await comes(card(RUN))) && /curl https:\/\/example\.com\/boat\.jpg/.test(await card(RUN).innerText()), await whole());
  await shot("command");
  await card(RUN).getByRole("button", { name: "Don’t allow" }).click();
  await sleep(1500);
  check("a no reaches Codex", heard().includes('answer {"decision":"decline"}'), heard().join(", "));
  await send("Then fetch another");
  await comes(card(RUN).getByRole("button", { name: "Always allow" }));
  await card(RUN).getByRole("button", { name: "Always allow" }).click();
  await sleep(1500);
  check("and so does an always, as its own rule", heard().some((m) => m.includes("acceptWithExecpolicyAmendment") && m.includes("curl")), heard().join(", "));
  await shot("answered");

  await send("Please serve it");
  await says("Answer to: Please serve it");
  const still = page.getByRole("list", { name: "Still running" });
  check("what it left running is shown", (await comes(still)) && /npm run dev/.test(await still.innerText()), await whole());
  await thread().locator("article").last().getByText("Activity").click();
  await thread().locator("article").last().getByText("npm run dev").first().click();
  check("a step has its command and what came out of it", /listening on 5173/.test(await thread().locator("article").last().innerText()), await whole());
  await shot("steps");
  await page.getByRole("button", { name: "Stop npm run dev" }).click();
  check("and can be stopped", await still.waitFor({ state: "detached", timeout: 15_000 }).then(() => true, () => false), heard().join(", "));

  await send("Fetch, and fetch it once more");
  const offer = thread().getByRole("group", { name: "Codex’s sandbox" }).last();
  check("Codex's own sandbox is offered where it asks", await comes(offer), await whole());
  await shot("sandbox");
  await offer.getByRole("button", { name: "Set up Codex’s sandbox" }).click();
  check("and set up", await says(/It counts from your next request on/), await whole());
  await shot("sandbox-set-up");
  await card(RUN).getByRole("button", { name: "Don’t allow" }).click();
  await sleep(1000);

  await page.getByRole("button", { name: "Access: Ask first" }).click();
  await shot("access");
  await page.getByRole("menuitemradio", { name: /^Full access/ }).click();
  await shot("full-access");
  await button("Give full access").click();
  await send("With full access");
  check("full access holds from the next request on, in the same chat", (await says("Answer to: With full access")) && heard().includes("thread/resume never danger-full-access untrusted"), await whole());
  await page.getByRole("button", { name: "Access: Full access" }).click();
  await page.getByRole("menuitemradio", { name: /^Ask first/ }).click();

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
  check("and doesn't ask about the folder again", (await card(FOLDER).count()) === 0 && heard().includes("thread/start on-request workspace-write untrusted"), await whole());
  await page.keyboard.press("Control+Comma");
  await page.getByRole("dialog").getByRole("button", { name: "Chat", exact: true }).click();
  await sleep(800);
  check("the settings have the answer, to be taken back", (await page.getByRole("button", { name: /^Ask again: Leaves out what this folder brings/ }).count()) === 1, (await page.getByRole("dialog").innerText()).slice(0, 600));
  await shot("settings");
} catch (e) {
  check("it ran to its end", false, `${e.stack} ${existsSync(asked) ? heard().join(", ") : ""}`);
  await shot("broke-off").catch(() => {});
}
await end();
process.exit(failed ? 1 : 0);
