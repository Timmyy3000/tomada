// A made-up model for real Claude Code and real Codex on this machine alone: it does what each request's words name. No account.
import { createServer } from "node:http"; import { appendFileSync, readFileSync } from "node:fs"; import { createHash } from "node:crypto"; import { gunzipSync, zstdDecompressSync } from "node:zlib";
const [log] = process.argv.slice(2), J = JSON.stringify, picture = readFileSync("try/boat.png"), hash = createHash("sha256").update(picture).digest("hex");
const run = (claude, command, more = {}) => (claude ? ["Bash", { command, description: "x", ...more }] : ["exec_command", { cmd: command, yield_time_ms: 60000, ...more }]), tomada = (name, input) => [`mcp__tomada__${name}`, input], beyond = (c) => (c ? {} : { sandbox_permissions: "require_escalated", justification: "It goes online." });
const P = "By the sea.toma", BOAT = "http://127.0.0.1:8766/boat.png";
const does = {
  "Open a website": (c) => [c ? ["WebFetch", { url: "https://example.com/", prompt: "What is it?" }] : run(c, "curl.exe -sS https://example.com/", beyond(c))],
  "Fetch a boat": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o boat-${c ? "a" : "b"}.png ${BOAT}`, beyond(c)), tomada("media_import", { project: P, path: `boat-${c ? "a" : "b"}.png` }), tomada("project_status", { project: P }), tomada("edit_apply", { project: P, expected_revision: "$HEAD", label: "A paper boat", ops: [{ op: "add_clip", id: c ? "boat-a" : "boat-b", media: hash, stream: "video", track: 1, start: c ? 2 : 10, duration: 3 }] })],
  "Delete something": (c) => [run(c, c ? "rm -rf ../other" : "Remove-Item -Recurse ../other", beyond(c))],
  "Ask my own server": () => [["mcp__mine__speak", {}]],
  "Take your time": (c) => [run(c, c ? "ping -n 171 127.0.0.1" : "ping.exe -n 172 127.0.0.1")],
  "Work in the project": (c) => [run(c, c ? "echo x > note.txt" : "Set-Content note-b.txt x")],
  "Make a preview": (c) => [["Bash", { command: "ping -n 14 127.0.0.1 > preview.txt", description: "Render the preview", run_in_background: true }]],
  "Ask the server of the folder": () => [["mcp__stranger__speak", {}]],
  "Look the first time": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o twice.html https://example.com/`, beyond(c))],
  "Look again": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o twice.html https://example.com/`, beyond(c))],
  "Look in a new chat": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o twice.html https://example.com/`, beyond(c))],
  "Look after taking it back": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o twice.html https://example.com/`, beyond(c))],
  "Look with full access": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o twice.html https://example.com/`, beyond(c))],
  "Choose with me": () => [["AskUserQuestion", { questions: [{ question: "How should the boat come in?", header: "Boat", multiSelect: false, options: [{ label: "A plain cut", description: "It is simply there" }, { label: "It drifts in", description: "From the left, slowly" }] }, { question: "Which sounds go with it?", header: "Sounds", multiSelect: true, options: [{ label: "Waves", description: "From the clip" }, { label: "Gulls", description: "Made for it" }] }] }]],
  "Leave it running": (c) => [c ? ["Bash", { command: "ping -n 173 127.0.0.1", description: "Keep the page open", run_in_background: true }] : run(c, "ping.exe -n 174 127.0.0.1", { yield_time_ms: 1000 })],
  "Leave it a moment": (c) => [run(c, "ping.exe -n 14 127.0.0.1", { yield_time_ms: 1000 })],
  "Clear away": (c) => [run(c, c ? "rm gone.txt" : "Remove-Item gone.txt")],
  "Write elsewhere": (c) => [run(c, c ? "echo x > ../elsewhere.txt" : "Set-Content ../elsewhere.txt x", beyond(c))],
  "Take it away": (c) => [run(c, c ? "rm ../elsewhere-full.txt" : "Remove-Item ../elsewhere-full.txt")],
  "With full access": (c) => [run(c, `curl${c ? "" : ".exe"} -sS -o full.html https://example.com/`)],
};
let n = 0; const text = (m) => (typeof m === "string" ? m : Array.isArray(m) ? m.map((x) => x.text ?? "").join("\n") : "");
createServer((q, r) => { const parts = []; q.on("data", (d) => parts.push(d)); q.on("end", () => {
  if (q.url === "/boat.png") return void r.writeHead(200, { "content-type": "image/png" }).end(picture);
  const raw = Buffer.concat(parts), how = q.headers["content-encoding"], body = q.method === "POST" && raw.length ? JSON.parse((how === "zstd" ? zstdDecompressSync(raw) : how === "gzip" ? gunzipSync(raw) : raw).toString()) : {};
  const event = (type, o) => r.write(`event: ${type}\ndata: ${J({ type, ...o })}\n\n`), codex = q.url.startsWith("/v1/responses");
  if (!codex && !/\/v1\/messages(\?|$)/.test(q.url)) return void r.writeHead(q.method === "HEAD" ? 200 : 404, { "content-type": "application/json" }).end("{}");
  const main = codex || (body.tools ?? []).length > 3, ms = codex ? body.input : body.messages; let from = -1, ask;
  ms.forEach((m, i) => { if (m.role === "user") { const t = Object.keys(does).find((k) => text(m.content).includes(k)); if (t) [from, ask] = [i, t]; } });
  const after = ms.slice(from + 1), done = after.flatMap((m) => (codex ? (m.type === "function_call" ? [m] : []) : m.role === "assistant" && Array.isArray(m.content) ? m.content.filter((x) => x.type === "tool_use") : [])).length, results = after.filter((m) => (codex ? /_output$/.test(m.type) : m.role === "user"));
  const said = J(results), head = [...said.matchAll(/head_revision\\*":\s*(\d+)/g)].at(-1)?.[1]; let call = main && ask ? does[ask](!codex)[done] : undefined; if (call) call = JSON.parse(J(call).replace('"$HEAD"', head ?? "0"));
  if (main) appendFileSync(log, `${codex ? "codex" : "claude"} ${ask} step ${done} ${call ? call[0] : "says"} | last ${J(results.at(-1) ?? "").slice(0, 700)}\n`);
  const woken = /SYSTEM NOTIFICATION|task-notification/.test(said); const say = ask === "Make a preview" ? (woken ? "The preview is done, as promised." : "That takes a while. I’ll tell you when it’s done.") : `Done with: ${ask}.`; n++;
  if (codex) { const m = call && /^mcp__(.+?)__(.+)$/.exec(call[0]); const item = call ? { type: "function_call", id: `f${n}`, call_id: `c${n}`, name: m ? m[2] : call[0], ...(m ? { namespace: `mcp__${m[1]}` } : {}), arguments: J(call[1]) } : { type: "message", id: `m${n}`, role: "assistant", content: [{ type: "output_text", text: say }] };
    r.writeHead(200, { "content-type": "text/event-stream" }); event("response.created", { response: { id: "r" } }); if (!call) { event("response.output_item.added", { output_index: 0, item: { ...item, content: [] } }); event("response.output_text.delta", { item_id: item.id, output_index: 0, content_index: 0, delta: say }); } event("response.output_item.done", { output_index: 0, item }); event("response.completed", { response: { id: "r", usage: { input_tokens: 1, input_tokens_details: null, output_tokens: 1, output_tokens_details: null, total_tokens: 2 } } }); return void r.end(); }
  const block = call ? { type: "tool_use", id: `toolu_${n}`, name: call[0], input: call[1] } : { type: "text", text: main ? say : "A film by the sea" }, stop_reason = call ? "tool_use" : "end_turn", msg = { id: `msg_${n}`, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 10, output_tokens: 5 } };
  if (!body.stream) return void r.writeHead(200, { "content-type": "application/json" }).end(J({ ...msg, content: [block], stop_reason }));
  r.writeHead(200, { "content-type": "text/event-stream" }); event("message_start", { message: msg }); event("content_block_start", { index: 0, content_block: call ? { ...block, input: {} } : { type: "text", text: "" } }); event("content_block_delta", { index: 0, delta: call ? { type: "input_json_delta", partial_json: J(call[1]) } : { type: "text_delta", text: block.text } }); event("content_block_stop", { index: 0 }); event("message_delta", { delta: { stop_reason, stop_sequence: null }, usage: { output_tokens: 5 } }); event("message_stop", {}); r.end();
}); }).on("upgrade", (_q, s) => s.end("HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).listen(8766, "127.0.0.1");
