// A made-up model for Claude Code on this machine alone: it repeats edits and answers that the real one gave. No account.
import { createServer } from "node:http";
import fs from "node:fs";
const [turnsFile, logFile] = process.argv.slice(2), turns = JSON.parse(fs.readFileSync(turnsFile, "utf8")), S = JSON.stringify;
const log = (...a) => fs.appendFileSync(logFile, a.join(" ") + "\n");
let n = 0;
createServer((q, r) => {
  const c = []; q.on("data", (d) => c.push(d)); q.on("end", () => {
    const raw = Buffer.concat(c).toString(); log(q.method, q.url, raw.length);
    if (q.method !== "POST") { r.writeHead(200); return r.end(); }
    if (/count_tokens/.test(q.url)) { r.writeHead(200, { "content-type": "application/json" }); return r.end('{"input_tokens":10}'); }
    if (!/messages/.test(q.url)) { r.writeHead(404, { "content-type": "application/json" }); return r.end("{}"); }
    const b = JSON.parse(raw), tools = (b.tools ?? []).map((t) => t.name), ms = b.messages;
    const words = (m) => (typeof m.content === "string" ? m.content : m.content.filter((x) => x.type === "text").map((x) => x.text).join("\n"));
    let at = -1, turn; ms.forEach((m, i) => { if (m.role === "user") { const t = turns.find((t) => words(m).includes(t.ask)); if (t) { turn = t; at = i; } } });
    const done = at < 0 ? 0 : ms.slice(at).flatMap((m) => (m.role === "assistant" && Array.isArray(m.content) ? m.content.filter((x) => x.type === "tool_use") : [])).length;
    for (const m of ms.slice(-1)) if (Array.isArray(m.content)) for (const x of m.content) if (x.type === "tool_result") log("result", S(x.content).slice(0, 1200));
    const own = tools.some((t) => /tomada/.test(t)), call = own && turn?.calls[done] ? structuredClone(turn.calls[done]) : undefined; log(b.model, "tools", tools.length, own, "turn", turn?.ask ?? "none", "done", done, "stream", b.stream);
    // The app's own words for its download, which are other ones on each system.
    if (call?.[1].download) { const m = [...raw.matchAll(/\d+ MB [0-9a-f]{6}/g)].map((x) => x[0]).filter((x) => x !== "671 MB 90a816"); if (m.length) call[1].download = m.at(-1); log("download", call[1].download); }
    const told = []; if (turn) for (const x of ms.slice(at)) if (Array.isArray(x.content)) for (const y of x.content) if (y.type === "tool_result") for (const z of S(y.content).matchAll(/\\*"(head_revision|revision|tip)\\*":(\d+)/g)) told.push([z[1], +z[2]]);
    const tip = (told.filter(([k]) => k === "head_revision").at(-1) ?? told.at(-1))?.[1], newest = told.filter(([k]) => k !== "head_revision").at(-1)?.[1];
    if (call) call[1] = JSON.parse(S(call[1]).replaceAll('"$HEAD"', String(tip)).replaceAll('"$TIP"', String(newest ?? tip)));
    if (call && turn.wait) { const until = Date.now() + turn.wait; while (Date.now() < until); }
    const id = "msg_" + ++n, say = own && turn ? turn.say : "Edit by the sea";
    const block = call ? { type: "tool_use", id: "toolu_" + n, name: call[0], input: call[1] } : { type: "text", text: say };
    const msg = { id, type: "message", role: "assistant", model: b.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 10, output_tokens: 5 } }, stop = call ? "tool_use" : "end_turn";
    if (!b.stream) { r.writeHead(200, { "content-type": "application/json" }); return r.end(S({ ...msg, content: [block], stop_reason: stop })); }
    r.writeHead(200, { "content-type": "text/event-stream" });
    const ev = (type, o) => r.write(`event: ${type}\ndata: ${S({ type, ...o })}\n\n`);
    ev("message_start", { message: msg });
    ev("content_block_start", { index: 0, content_block: call ? { ...block, input: {} } : { type: "text", text: "" } });
    ev("content_block_delta", { index: 0, delta: call ? { type: "input_json_delta", partial_json: S(call[1]) } : { type: "text_delta", text: say } });
    ev("content_block_stop", { index: 0 }); ev("message_delta", { delta: { stop_reason: stop, stop_sequence: null }, usage: { output_tokens: 5 } }); ev("message_stop", {}); r.end();
  });
}).listen(8766, "127.0.0.1", () => log("listening"));
