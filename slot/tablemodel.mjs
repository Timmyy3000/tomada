// tablemodel.mjs <port>: a made-up model for Claude Code, on this machine alone, that answers with a wide table. No account.
import { createServer } from "node:http";
const T = "Here are the ums. Taking them out makes the film 4.2 seconds shorter.\n\n| Nr | Word | Clip | From | To | Length | Before it | After it |\n|---|---|---|---|---|---|---|---|\n" + Array.from({ length: 8 }, (_, i) => `| ${i + 1} | um | talk-${i + 1} | 0:${10 + i * 3}.250 | 0:${10 + i * 3}.780 | 0.53 s | wooden boat | and we begin |`).join("\n") + "\n\nShall I take them out?";
createServer((q, r) => { let b = ""; q.on("data", (d) => (b += d)); q.on("end", () => {
  if (!/messages(\?.*)?$/.test(q.url)) return r.writeHead(404), r.end();
  const model = JSON.parse(b).model, ev = (type, o = {}) => r.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...o })}\n\n`);
  r.writeHead(200, { "content-type": "text/event-stream" });
  ev("message_start", { message: { id: "m", type: "message", role: "assistant", model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } });
  ev("content_block_start", { index: 0, content_block: { type: "text", text: "" } }); ev("content_block_delta", { index: 0, delta: { type: "text_delta", text: T } }); ev("content_block_stop", { index: 0 });
  ev("message_delta", { delta: { stop_reason: "end_turn", stop_sequence: null }, usage: { output_tokens: 1 } }); ev("message_stop"); r.end();
}); }).listen(Number(process.argv[2]), "127.0.0.1");
