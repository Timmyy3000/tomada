// samplemodel.mjs <port>: a made-up model for Claude Code, on this machine alone, that does what the sample film's sentences ask with Tomada's own tools. No account.
import { createServer } from "node:http";
const S = JSON.stringify; let n = 0;
createServer((q, r) => { let b = ""; q.on("data", (d) => (b += d)); q.on("end", () => {
  if (!/messages(\?.*)?$/.test(q.url)) return r.writeHead(404), r.end();
  const body = JSON.parse(b), k = ++n, calls = body.messages.flatMap((m) => (Array.isArray(m.content) ? m.content.map((c) => ({ ...c, role: m.role })) : [{ type: "text", text: m.content, role: m.role }]));
  const lastAsk = calls.findLastIndex((c) => c.role === "user" && c.type === "text" && /pauses|captions|title/i.test(c.text)), since = calls.slice(lastAsk + 1), made = since.filter((c) => c.type === "tool_use").map((c) => c.name.replace("mcp__tomada__", "")), said = S(since.findLast((c) => c.type === "tool_result")?.content ?? "");
  const ask = calls[lastAsk]?.text ?? "", tools = (body.tools ?? []).some((t) => t.name === "mcp__tomada__speech_tighten"), project = "Paper boat.toma";
  const head = Number(/head_revision\\*":\s*(\d+)/.exec(said)?.[1]);
  let step = null, text = "Fine.";
  if (tools && !made.length) step = ["project_status", { project }];
  else if (tools && made.length === 1) step = /title/i.test(ask) ? ["edit_apply", { project, expected_revision: head, label: "Make the title bigger and red", ops: [{ op: "update_text", id: "title", size_px: 220, color: "#d63a2f" }] }] : /captions/i.test(ask) ? ["captions_make", { project, expected_revision: head }] : ["speech_tighten", { project, expected_revision: head }];
  else if (tools) text = /"error/.test(said) ? "That went wrong: " + said.slice(0, 200) : /title/i.test(ask) ? "The title is bigger, and red." : /captions/i.test(ask) ? "The captions are there." : "Both ums and the long pauses are out. The film is 7.6 seconds shorter.";
  r.writeHead(200, { "content-type": "text/event-stream" }); const ev = (type, o = {}) => r.write(`event: ${type}\ndata: ${S({ type, ...o })}\n\n`);
  ev("message_start", { message: { id: "m" + k, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } });
  ev("content_block_start", { index: 0, content_block: step ? { type: "tool_use", id: "toolu_" + k, name: "mcp__tomada__" + step[0], input: {} } : { type: "text", text: "" } });
  ev("content_block_delta", { index: 0, delta: step ? { type: "input_json_delta", partial_json: S(step[1]) } : { type: "text_delta", text } }); ev("content_block_stop", { index: 0 });
  ev("message_delta", { delta: { stop_reason: step ? "tool_use" : "end_turn", stop_sequence: null }, usage: { output_tokens: 1 } }); ev("message_stop"); r.end();
}); }).listen(Number(process.argv[2]), "127.0.0.1");
