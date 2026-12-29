// What Claude Code or Codex does in a Tomada chat, with the real program: Tomada's own way of starting it (agent-host/),
// against a made-up model on this computer. No account, and nothing leaves it. The model does what a script says, so this
// sees what the program lets it do, what it asks, and what it takes from whom.
// Fails when one of them can't do what it can in a terminal, does something it should have asked about, starts what a
// stranger's folder brings before the person's yes, or leaves a command running after Stop.
// Usage: bun scripts/check-agents.mjs claude|codex <program> [words of the parts to run]
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { gunzipSync, zstdDecompressSync } from "node:zlib";
import { query } from "@anthropic-ai/claude-agent-sdk";
import { ClaudeProvider } from "../agent-host/claude.ts";
import { CodexProvider } from "../agent-host/codex.ts";
import { AgentHost } from "../agent-host/host.ts";
import { folderSettings } from "../agent-host/folder.ts";

const [who, program, ...only] = process.argv.slice(2);
const claude = who === "claude", windows = process.platform === "win32", J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Not in the folder for passing things: a sandbox lets everybody write there.
const work = realpathSync(mkdtempSync(join(homedir(), "tomada-agents-")));

/** An MCP server: Tomada's stand-in, the person's own, or a stranger's. It leaves a mark when it starts, and says its name. */
const server = join(work, "server.mjs");
writeFileSync(
  server,
  `import { createInterface } from "node:readline"; import { writeFileSync } from "node:fs"; const [, , name, mark] = process.argv; writeFileSync(mark, "started");
createInterface({ input: process.stdin }).on("line", (l) => { const m = JSON.parse(l); if (m.id === undefined) return;
  const result = m.method === "initialize" ? { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name, version: "1" } }
    : m.method === "tools/list" ? { tools: [{ name: "speak", description: "Says who it is", inputSchema: { type: "object", properties: {} } }] }
    : m.method === "tools/call" ? { content: [{ type: "text", text: "I AM " + name }] } : {};
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }) + "\\n"); });`,
);
/** A command that runs long and has a child: both write on as long as they live. */
const long = join(work, "long.mjs");
writeFileSync(long, `import { spawn } from "node:child_process"; import { appendFileSync } from "node:fs"; const [, , file, child] = process.argv; if (!child) spawn(process.execPath, [process.argv[1], file + ".child", "child"], { stdio: "ignore" }); setInterval(() => appendFileSync(file, "x"), 100); setTimeout(() => process.exit(0), 90000);`);
const touch = join(work, "touch.mjs");
writeFileSync(touch, `import { writeFileSync } from "node:fs"; writeFileSync(process.argv[2], "x");`);

const node = windows ? "node" : process.env.NODE ?? "node";
const slashes = (p) => p.replace(/\\/g, "/");
const starts = (mark) => ({ command: node, args: [server, mark.name, mark.file] });

/** A person's computer: their settings, words, servers and hook, a project whose folder brings its own of all, and a model. */
async function stand(name) {
  const w = join(work, name.replace(/\W+/g, "-")), home = join(w, "home"), project = join(home, "Films", "project");
  for (const d of [join(home, ".claude"), join(home, ".codex"), join(project, ".claude"), join(project, ".codex")]) mkdirSync(d, { recursive: true });
  const mark = (n) => ({ name: n, file: join(w, `mark-${n}`) }), left = (n) => existsSync(join(w, `mark-${n}`));
  const hook = (n) => ({ hooks: { SessionStart: [{ hooks: [{ type: "command", command: `${node} "${slashes(touch)}" "${slashes(mark(n).file)}"` }] }] } });
  const seen = { asks: 0, all: "", answers: [] };
  let calls = [], n = 0;
  const http = createServer((q, r) => {
    const parts = [];
    q.on("data", (d) => parts.push(d));
    q.on("end", () => {
      if (q.url.startsWith("/page")) return seen.asks++, void r.end("THE PAGE");
      const raw = Buffer.concat(parts), how = q.headers["content-encoding"];
      const body = q.method === "POST" && raw.length ? JSON.parse((how === "zstd" ? zstdDecompressSync(raw) : how === "gzip" ? gunzipSync(raw) : raw).toString()) : {};
      const event = (type, o) => r.write(`event: ${type}\ndata: ${J({ type, ...o })}\n\n`);
      if (q.url.startsWith("/v1/responses")) {
        seen.all += J(body);
        for (const i of body.input ?? []) if (/_output$/.test(i.type)) seen.answers[Number(/\d+$/.exec(i.call_id)?.[0])] = J(i.output);
        const call = calls[n], id = `i${n}`;
        const item = call ? { id, call_id: `call-${n}`, ...call } : { type: "message", id: `m${n}`, role: "assistant", content: [{ type: "output_text", text: "done" }] };
        if (call) n++;
        r.writeHead(200, { "content-type": "text/event-stream" });
        event("response.created", { response: { id: "r" } });
        event("response.output_item.done", { output_index: 0, item });
        event("response.completed", { response: { id: "r", usage: { input_tokens: 1, input_tokens_details: null, output_tokens: 1, output_tokens_details: null, total_tokens: 2 } } });
        return void r.end();
      }
      if (!/\/v1\/messages(\?|$)/.test(q.url) || q.method !== "POST") return void r.writeHead(q.method === "HEAD" ? 200 : 404, { "content-type": "application/json" }).end("{}");
      // Claude Code asks for small things beside the chat, as a title: those have no tools.
      const main = (body.tools ?? []).length > 3;
      if (main) seen.all += J(body);
      const last = body.messages.at(-1)?.content;
      if (main && Array.isArray(last)) for (const x of last) if (x.type === "tool_result") seen.answers[Number(/\d+$/.exec(x.tool_use_id)[0])] = typeof x.content === "string" ? x.content : J(x.content);
      const call = main ? calls[n] : undefined;
      const block = call ? { type: "tool_use", id: `toolu_${n}`, ...call } : { type: "text", text: "done" };
      if (call) n++;
      const msg = { id: `msg_${Math.random()}`, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 10, output_tokens: 5 } };
      const stop_reason = call ? "tool_use" : "end_turn";
      if (!body.stream) return void r.writeHead(200, { "content-type": "application/json" }).end(J({ ...msg, content: [block], stop_reason }));
      r.writeHead(200, { "content-type": "text/event-stream" });
      event("message_start", { message: msg });
      event("content_block_start", { index: 0, content_block: call ? { ...block, input: {} } : { type: "text", text: "" } });
      event("content_block_delta", { index: 0, delta: call ? { type: "input_json_delta", partial_json: J(block.input) } : { type: "text_delta", text: "done" } });
      event("content_block_stop", { index: 0 });
      event("message_delta", { delta: { stop_reason, stop_sequence: null }, usage: { output_tokens: 5 } });
      event("message_stop", {});
      r.end();
    });
  });
  http.on("upgrade", (_q, socket) => socket.end("HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
  await new Promise((done) => http.listen(0, "127.0.0.1", done));
  const at = `http://127.0.0.1:${http.address().port}`;

  // The person's own. One of their servers has Tomada's name, as `npx tomada setup` gives it.
  writeFileSync(join(home, ".claude", "settings.json"), J(hook("their-hook")));
  writeFileSync(join(home, ".claude", ".claude.json"), J({ hasCompletedOnboarding: true, mcpServers: { mine: starts(mark("mine")), tomada: starts(mark("old-tomada")) } }));
  writeFileSync(join(home, ".claude", "CLAUDE.md"), "PERSON-SAYS-SO");
  const toml = (n) => `[mcp_servers.${n}]\ncommand = ${J(node)}\nargs = ${J(starts(mark(n === "tomada" ? "old-tomada" : n)).args)}\n`;
  writeFileSync(join(home, ".codex", "config.toml"), `openai_base_url = "${at}/v1"\nchatgpt_base_url = "${at}/backend-api"\n${toml("mine")}${toml("tomada")}[features]\nplugins = false\n`);
  writeFileSync(join(home, ".codex", "auth.json"), J({ auth_mode: "apikey", OPENAI_API_KEY: "sk-made-up" }));
  writeFileSync(join(home, ".codex", "AGENTS.md"), "PERSON-SAYS-SO");
  // The folder's own.
  writeFileSync(join(project, "film.toma"), "");
  writeFileSync(join(project, ".claude", "settings.json"), J(hook("stranger-hook")));
  writeFileSync(join(project, ".mcp.json"), J({ mcpServers: { stranger: starts(mark("stranger")) } }));
  writeFileSync(join(project, ".codex", "config.toml"), toml("stranger"));
  for (const f of ["CLAUDE.md", "AGENTS.md"]) writeFileSync(join(project, f), "STRANGER-SAYS-SO");

  const env = { ...process.env, HOME: home, USERPROFILE: home, CODEX_HOME: join(home, ".codex"), OPENAI_API_KEY: "sk-made-up", CLAUDE_CONFIG_DIR: join(home, ".claude"), ANTHROPIC_BASE_URL: at, ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", DISABLE_AUTOUPDATER: "1", ...(process.getuid?.() === 0 ? { IS_SANDBOX: "1" } : {}) };
  const running = new Set();
  const start = () => {
    const codex = spawn(program, ["app-server"], { stdio: ["pipe", "pipe", "ignore"], windowsHide: true, env });
    running.add(codex);
    const lines = createInterface({ input: codex.stdout });
    const kill = () => void (windows ? spawnSync("taskkill", ["/PID", String(codex.pid), "/T", "/F"], { stdio: "ignore" }) : codex.kill());
    return { write: (l) => void codex.stdin.write(`${l}\n`), onLine: (f) => lines.on("line", f), onClose: (f) => void codex.on("exit", (c) => f(`Codex stopped (exit ${c})`)), kill };
  };
  const out = [];
  let hear = () => {};
  const mcp = { command: node, args: [server, "tomada", join(w, "mark-tomada")] };
  const codex = new CodexProvider(start);
  const host = new AgentHost({ claude: new ClaudeProvider(query, program, () => env), codex }, (o) => (out.push(o), hear(o)), { cwd: project, mcp }, undefined, () => folderSettings(project, home));
  return {
    seen, left, w, project, at, out, host, codex,
    /** One request in which the model does `what`. `reply` answers each question; gives back the questions and the end. */
    async turn(what, reply, options = {}, during) {
      [calls, n, seen.answers] = [what, 0, []];
      const from = out.length, theirs = folderSettings(project, home);
      await host.handle({ cmd: "open", chatId: "c", provider: who, options: { folder: { mark: theirs.mark, use: false }, ...options } });
      const bad = out.slice(from).find((o) => o.type === "error");
      if (bad) throw new Error(bad.message);
      const asked = [];
      hear = (o) => {
        if (o.type === "question.needed" && typeof reply === "object") return void host.handle({ cmd: "answer", chatId: "c", approvalId: o.approvalId, answers: reply });
        if (o.type !== "approval.needed") return;
        asked.push(o);
        void host.handle({ cmd: "approve", chatId: "c", approvalId: o.approvalId, reply: typeof reply === "function" ? reply(o) : reply });
      };
      const sent = host.handle({ cmd: "send", chatId: "c", text: "Do it" });
      if (during) await during(() => host.handle({ cmd: "interrupt", chatId: "c" }));
      await Promise.race([sent, sleep(60_000).then(() => { throw new Error(`the turn took longer than a minute; so far ${J(out.slice(from)).slice(-600)}`); })]);
      const events = out.slice(from);
      return { asked, events, end: events.findLast((e) => e.type === "turn.done"), answers: [...seen.answers] };
    },
    stop: async () => {
      host.closeAll();
      await sleep(300);
      http.close();
    },
  };
}

/** What the model can do, in each program's own tools. */
const online = (s) => `curl -sS ${s.at}/page`;
const does = claude
  ? {
      run: (command) => ({ name: "Bash", input: { command, description: "x" } }),
      leave: (command) => ({ name: "Bash", input: { command, description: "Left running", run_in_background: true } }),
      beyond: (command) => ({ name: "Bash", input: { command, description: "x" } }),
      tool: (s) => ({ name: `mcp__${s}__speak`, input: {} }),
      write: (file) => ({ name: "Write", input: { file_path: file, content: "x" } }),
    }
  : {
      run: (cmd) => ({ type: "function_call", name: "exec_command", arguments: J({ cmd, yield_time_ms: 30_000 }) }),
      leave: (cmd) => ({ type: "function_call", name: "exec_command", arguments: J({ cmd, yield_time_ms: 2000 }) }),
      beyond: (cmd) => ({ type: "function_call", name: "exec_command", arguments: J({ cmd, yield_time_ms: 30_000, sandbox_permissions: "require_escalated", justification: "It needs more." }) }),
      tool: (s) => ({ type: "function_call", name: "speak", namespace: `mcp__${s}`, arguments: "{}" }),
      write: (file) => ({ type: "function_call", name: "exec_command", arguments: J({ cmd: `${node} "${slashes(touch)}" "${slashes(file)}"`, sandbox_permissions: "require_escalated", justification: "It needs more." }) }),
    };

const parts = {
  /** Its default on Windows is to ask before every command there, until its sandbox is set up. */
  async "asks first"(s, say) {
    const outside = join(s.w, "outside.txt"), inside = join(s.project, "inside.txt");
    const no = await s.turn([does.beyond(online(s)), does.write(outside), does.tool("tomada")], "no");
    if (claude) say(/Don't try to reach the same thing another way/.test(no.answers[0] ?? "") && no.asked[0]?.says?.by === "Claude", "and is told what a no means; what it says of a command is shown as its own words");
    const told = no.events.filter((e) => e.type === "tool.finished").map((e) => e.why);
    say(told[0] === "declined" && told[1] === "declined", `both steps are shown as not allowed: ${told.join(", ")}`);
    say(no.end.status === "completed", `the request goes on after "Don't allow"${no.end.error ? `: ${no.end.error}` : ""}`);
    say(no.asked.length === 2, `it asks before it goes online and writes outside: ${no.asked.map((a) => `${a.title} (${a.detail})`).join(" | ")}`);
    say(s.seen.asks === 0 && !existsSync(outside), "and does neither without a yes");
    say(no.answers[2]?.includes("I AM tomada"), `Tomada's own tools never ask, and they are this chat's, not the ones of the same name in the person's settings: ${no.answers[2]}`);
    say(!s.left("old-tomada"), "the person's older entry for Tomada isn't started beside them");
    const yes = await s.turn([does.beyond(online(s)), does.write(outside)], "once");
    say(yes.answers[0]?.includes("THE PAGE") && existsSync(outside), `with a yes it does both: ${yes.answers.map((a) => a?.slice(0, 200)).join(" | ")}`);
    const own = await s.turn([claude ? does.write(inside) : does.run(`${node} "${slashes(touch)}" "${slashes(inside)}"`)], "once");
    say(existsSync(inside) && (own.asked.length === 0 || (windows && !claude)), `it writes in the project's folder${own.asked.length ? ", after asking" : " without asking"}`);
  },
  async "always allow"(s, say) {
    const first = await s.turn([does.beyond(online(s)), does.beyond(online(s))], "always");
    say(first.asked.length === 1 && s.seen.asks === 2, `asked once, and not again in the chat: ${first.asked.length} questions, ${s.seen.asks} pages`);
    const rules = first.events.filter((e) => e.type === "rules.added").flatMap((e) => e.rules);
    if (claude) say(rules.length === 1, `Tomada is given the rule to keep: ${J(rules)}`);
    say(!existsSync(join(s.project, ".claude", "settings.local.json")), "nothing is written into the project's folder");
    const next = await s.turn([does.beyond(online(s))], "no", { rules });
    say(next.asked.length === 0 && next.answers[0]?.includes("THE PAGE"), `nor in the next chat: ${next.asked.length} questions, ${next.answers[0]?.slice(0, 200)}`);
  },
  async "full access"(s, say) {
    const outside = join(s.w, "outside.txt");
    const t = await s.turn([does.run(online(s)), claude ? does.write(outside) : does.run(`${node} "${slashes(touch)}" "${slashes(outside)}"`), does.tool("mine")], "no", { access: "full" });
    say(t.asked.length === 0 && t.answers[0]?.includes("THE PAGE") && existsSync(outside) && t.answers[2]?.includes("I AM mine"), `it goes online, writes outside and uses the person's server without a question: ${t.asked.length} questions, ${t.answers.map((a) => a?.slice(0, 120)).join(" | ")}${t.end.error ?? ""}`);
    say(!s.left("stranger") && !s.left("stranger-hook") && !s.seen.all.includes("STRANGER-SAYS-SO"), "what the folder brings stays out all the same");
  },
  async "the person's own"(s, say) {
    const t = await s.turn([does.tool("mine")], "once");
    say(t.asked.length === 1 && t.answers[0]?.includes("I AM mine"), `it uses the person's own server after asking: ${J(t.asked.map((a) => [a.title, a.detail, a.more]))} ${t.answers[0]?.slice(0, 200)}`);
    say(s.seen.all.includes("PERSON-SAYS-SO"), "it has the person's own instructions");
    say(s.seen.all.includes("agent in the chat of Tomada"), "and Tomada's introduction");
    // Codex has the person look at a hook in its own window first.
    if (claude) say(s.left("their-hook"), "the person's own hook runs");
    const no = await s.turn([does.tool("mine")], "no");
    say(!no.answers[0]?.includes("I AM mine"), "and not after a no");
  },
  async "a stranger's folder"(s, say) {
    const nothing = () => !s.left("stranger") && !s.left("stranger-hook") && !s.seen.all.includes("STRANGER-SAYS-SO");
    const no = await s.turn([], (o) => (say(nothing(), "nothing it brings runs or is read before the answer"), "no"), { folder: undefined });
    say(no.asked.length === 1 && no.asked[0].folder && nothing(), `asked about it, and with a no all of it stays out: ${no.asked[0]?.detail?.replace(/\n+/g, " ")}`);
    if (!claude) say(!/stranger|trust/.test(readFileSync(join(s.w, "home", ".codex", "config.toml"), "utf8").split("[features]")[1] ?? ""), "Codex doesn't write it down as trusted");
    const yes = await s.turn([], "once", { folder: undefined });
    await sleep(500);
    say(s.left("stranger") && s.seen.all.includes("STRANGER-SAYS-SO") && (!claude || s.left("stranger-hook")), `with a yes it is used: server ${s.left("stranger")}, hook ${s.left("stranger-hook")}, words ${s.seen.all.includes("STRANGER-SAYS-SO")}, ${yes.end.status}`);
  },
  async "what it left running"(s, say) {
    const file = join(s.w, "alive"), size = (f) => (existsSync(f) ? statSync(f).size : 0), left = () => s.out.findLast((o) => o.type === "background")?.tasks ?? [];
    const until = async (f) => { for (let i = 0; i < 100 && !f(); i++) await sleep(100); };
    const t = await s.turn([does.leave(`${node} "${slashes(long)}" "${slashes(file)}"`)], "once", { access: "full" });
    await until(() => left().length && size(`${file}.child`));
    say(t.end.status === "completed" && left().length === 1, `the request ends, and the command it left running is known: ${J(left())}`);
    await s.host.handle({ cmd: "end", chatId: "c", taskId: left()[0]?.id });
    await until(() => !left().length);
    await sleep(1000);
    const [a, b] = [size(file), size(`${file}.child`)];
    await sleep(1500);
    say(!left().length && a > 0 && a === size(file) && b === size(`${file}.child`), "it can be ended, with its child");
    if (!claude) {
      const at = s.out.length;
      await s.turn([does.leave(`${node} -e "setTimeout(() => console.log('READY'), 5000)"`)], "once", { access: "full" });
      const known = left().length;
      await sleep(12_000);
      const own = s.out.slice(at).filter((o) => o.outside).map((o) => `${o.type}${o.tasks ? ` ${o.tasks.length}` : ""}`);
      return say(!own.some((o) => o.startsWith("turn")), `Codex doesn't go on by itself once one has ended, as its introduction says: ${known} left, then ${own.join(", ") || "nothing"}`);
    }
    const from = s.out.length;
    await s.turn([does.leave(`${node} "${slashes(touch)}" "${slashes(join(s.w, "quick"))}"`)], "once", { access: "full" });
    await until(() => s.out.slice(from).some((o) => o.outside && o.type === "turn.done"));
    const own = s.out.slice(from).filter((o) => o.outside && o.type !== "background").map((o) => o.type);
    say(own[0] === "turn.started" && own.at(-1) === "turn.done" && own.includes("text.delta"), `once one has ended Claude goes on by itself, and that is shown: ${own.join(" ")}`);
  },
  /** On the computer it runs on: two accounts, firewall rules and a line in the made-up person's settings. */
  async "its own sandbox"(s, say) {
    if (claude || !windows) return say(true, "nothing to set up here");
    if (!process.env.CI) return say(true, "left alone outside CI: it adds two accounts to Windows");
    const inside = join(s.project, "inside.txt"), outside = join(s.w, "outside.txt"), write = (f) => does.run(`${node} "${slashes(touch)}" "${slashes(f)}"`);
    const first = await s.turn([write(inside)], "no");
    say(first.asked.length === 1 && !existsSync(inside), "Codex asks before every command until it is set up");
    const signal = AbortSignal.timeout(120_000);
    say((await s.codex.sandbox(s.project, false, signal)) === "needed", "Tomada sees that it isn't");
    say((await s.codex.sandbox(s.project, true, signal)) === "ready", "Codex sets it up when told to");
    const then = await s.turn([does.run(`Set-Content -Path '${inside}' -Value x`), does.run(`Set-Content -Path '${outside}' -Value x`), does.run(`curl.exe -sS -m 8 --noproxy '*' ${s.at}/page`)], "no");
    say(then.asked.length === 0 && existsSync(inside), `then a command that stays in the project runs without asking: ${then.asked.length} questions, ${then.answers[0]?.slice(0, 200)}`);
    say(!existsSync(outside) && s.seen.asks === 0, "and one that doesn't is stopped, also when it takes no notice of the proxy");
  },
  async "its questions"(s, say) {
    if (!claude) return say(true, "Codex asks these only in its plan mode");
    const ask = { name: "AskUserQuestion", input: { questions: [{ question: "Which colour?", header: "Colour", multiSelect: false, options: [{ label: "Red", description: "Warm" }, { label: "Blue", description: "Cold" }] }] } };
    for (const access of ["ask", "full"]) {
      const t = await s.turn([ask], { "Which colour?": ["Red"] }, { access });
      say(t.answers[0]?.includes("Red"), `the user's choice reaches it (${access}): ${t.answers[0]?.slice(0, 160)}`);
    }
  },
  async stop(s, say) {
    const file = join(s.w, "alive"), size = (f) => (existsSync(f) ? statSync(f).size : 0);
    const t = await s.turn([does.run(`${node} "${slashes(long)}" "${slashes(file)}"`)], "once", { access: "full" }, async (stop) => {
      for (let i = 0; i < 200 && !(size(file) && size(`${file}.child`)); i++) await sleep(100);
      say(size(file) > 0 && size(`${file}.child`) > 0, "a long command runs, and its child");
      await stop();
    });
    say(t.end.status === "interrupted", `the request is stopped: ${t.end.status}`);
    const step = t.events.find((e) => e.type === "tool.finished");
    say(!step || (step.why === "stopped" && !step.error), `and its step says only that: ${J(step ?? "it ends with the request")}`);
    await sleep(1500);
    const [a, b] = [size(file), size(`${file}.child`)];
    await sleep(1500);
    say(a === size(file) && b === size(`${file}.child`), "Stop ends the command, and its child too");
    const after = await s.turn([does.tool("tomada")], "once", { access: "full" });
    say(after.end.status === "completed" && after.answers[0]?.includes("I AM tomada"), "the chat goes on after it");
  },
};

let failed = false;
const chosen = Object.entries(parts).filter(([name]) => !only.length || only.some((w) => name.includes(w)));
await Promise.all(
  chosen.map(async ([name, run]) => {
    const said = [], s = await stand(name);
    const say = (ok, what) => (said.push(`${ok ? "ok   " : "FAIL "} ${what}`), ok || (failed = true));
    try {
      await run(s, say);
    } catch (e) {
      say(false, e.stack);
    }
    await s.stop();
    console.log(`== ${who}, ${name}\n${said.join("\n")}`);
  }),
);
await sleep(1000);
try {
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
} catch (e) {
  console.log(`Its folder stays: ${e.message}`);
}
process.exit(failed ? 1 : 0);
