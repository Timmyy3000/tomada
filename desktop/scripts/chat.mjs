// The app's chat without its window, for a trial with the real programs and somebody's own account: the same agent host,
// with Tomada's engine beside it. Says what the agent does as it does it, and answers its questions as told.
// Usage: bun scripts/chat.mjs claude|codex <film.toma> [options] "request" ["next request"...]
//   --engine <file>   the engine (tomada-mcp), else the one on the PATH
//   --program <file>  Claude Code or Codex, else the one on the PATH
//   --access full     never asks; else it asks first
//   --reply no        what every question is answered with: once (the default), always or no
//   --folder no       whether what the folder brings for the agent is used: yes or no (the default)
//   --stop 20         presses Stop after so many seconds, in each request
//   --model, --effort as the program names them
import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { basename, delimiter, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { query } from "@anthropic-ai/claude-agent-sdk";
import { ClaudeProvider } from "../agent-host/claude.ts";
import { CodexProvider } from "../agent-host/codex.ts";
import { folderSettings } from "../agent-host/folder.ts";
import { AgentHost } from "../agent-host/host.ts";
import { programOf } from "../agent-host/shim.ts";

const [who, film, ...rest] = process.argv.slice(2);
const given = {}, requests = [];
for (let i = 0; i < rest.length; i++) if (rest[i].startsWith("--")) given[rest[i].slice(2)] = rest[++i]; else requests.push(rest[i]);
if (!/^(claude|codex)$/.test(who ?? "") || !film || !existsSync(film) || !requests.length) {
  console.error('Usage: bun scripts/chat.mjs claude|codex <film.toma> [options] "request" ["next request"...]');
  process.exit(2);
}
const windows = process.platform === "win32", root = dirname(resolve(film)), project = basename(film);
const onPath = (name) => (process.env.PATH ?? "").split(delimiter).flatMap((d) => (windows ? [`${name}.exe`, `${name}.cmd`] : [name]).map((n) => join(d, n))).find((p) => existsSync(p));
const need = (what, file) => file ?? (console.error(`${what} isn't on the PATH.`), process.exit(2));
const program = programOf(need(who, given.program ?? onPath(who))), engine = need("tomada-mcp", given.engine ?? onPath("tomada-mcp"));

const startCodex = () => {
  const child = spawn(program, ["app-server"], { stdio: ["pipe", "pipe", "ignore"], windowsHide: true, shell: /\.cmd$/i.test(program) });
  const lines = createInterface({ input: child.stdout });
  return { write: (l) => void child.stdin.write(`${l}\n`), onLine: (f) => lines.on("line", f), onClose: (f) => void child.on("exit", (c) => f(`Codex stopped (exit ${c}).`)), kill: () => void (windows ? spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" }) : child.kill()) };
};

const began = Date.now();
const say = (...words) => console.log(`${((Date.now() - began) / 1000).toFixed(1).padStart(6)}  ${words.join(" ")}`);
const brief = (v, most = 600) => { const t = typeof v === "string" ? v : JSON.stringify(v ?? ""); return t.length > most ? `${t.slice(0, most)}…` : t; };
let text = "", failed = false;
const said = () => text && (say("SAYS", text.trim()), (text = ""));
const hear = (o) => {
  if (o.type === "text.delta") return void (text += o.text);
  said();
  const by = o.outside ? "(by itself) " : "";
  if (o.type === "tool.started") say(`${by}DOES`, o.server ? `${o.name} of ${o.server}` : o.name, brief(o.input));
  else if (o.type === "tool.finished") say(o.ok ? "DONE" : { declined: "NOT ALLOWED", stopped: "STOPPED" }[o.why] ?? "FAILED", brief(o.error ?? o.output ?? ""));
  else if (o.type === "approval.needed") {
    const reply = o.folder ? (given.folder === "yes" ? "once" : "no") : (given.reply ?? "once");
    say("ASKS", `${o.title}: ${o.says ? `(${o.says.by} says: ${o.says.words}) ` : ""}${brief(o.detail ?? "")}${o.more ? ` [${o.more.for}: ${o.more.what}]` : ""}`, "->", reply);
    void host.handle({ cmd: "approve", chatId: "c", approvalId: o.approvalId, reply });
  } else if (o.type === "question.needed") {
    // The first choice of each, as nobody is there.
    const answers = Object.fromEntries(o.questions.map((q) => [q.id, [q.options[0]?.label ?? "Yes"]]));
    say("ASKS", brief(o.questions), "->", JSON.stringify(answers));
    void host.handle({ cmd: "answer", chatId: "c", approvalId: o.approvalId, answers });
  } else if (o.type === "background") say("STILL RUNNING", o.tasks.map((t) => t.what).join(", ") || "nothing");
  else if (o.type === "turn.done") say(`${by}ENDED`, o.status, o.error ?? "", (o.models ?? []).join(", "));
  else if (o.type === "error" || o.type === "gone") say("ERROR", o.message);
  else if (o.type === "edit.landed" || o.type === "rules.added") say(o.type, JSON.stringify(o.rules ?? o.revision ?? ""));
  if (o.type === "error" || (o.type === "turn.done" && o.status === "failed")) failed = true;
};
const host = new AgentHost({ claude: new ClaudeProvider(query, program), codex: new CodexProvider(startCodex) }, hear, { cwd: root, mcp: { command: resolve(engine), args: ["--no-app", "--root", root] } }, undefined, () => folderSettings(root));

await host.handle({ cmd: "open", chatId: "c", provider: who, options: { access: given.access, model: given.model, effort: given.effort } });
for (const request of failed ? [] : requests) {
  say("REQUEST", request);
  const timer = given.stop && setTimeout(() => (say("STOP"), void host.handle({ cmd: "interrupt", chatId: "c" })), given.stop * 1000);
  // As the app names the film to the agent (src/adapter/agent.ts, promptOf).
  await host.handle({ cmd: "send", chatId: "c", text: `${request}\n\n(Open project: ${JSON.stringify(project)}, the \`project\` argument of the tomada tools.)` });
  clearTimeout(timer);
}
host.closeAll();
await new Promise((r) => setTimeout(r, 500));
process.exit(failed ? 1 : 0);
