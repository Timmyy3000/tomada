// claudemodel.mjs <project> <end>: a made-up model for Claude Code, on this machine alone: one long export through Tomada's tools, then a sentence. No account, nothing leaves.
import { createServer } from "node:http";
import fs from "node:fs";
const [project, end] = process.argv.slice(2), S = JSON.stringify;
const log = (...a) => fs.appendFileSync("C:/out/claude-model.txt", new Date().toISOString() + " " + a.join(" ") + "\r\n");
let n = 0;
createServer((q, r) => {
  let b = "";
  q.on("data", (d) => (b += d));
  q.on("end", () => {
    if (!/messages(\?.*)?$/.test(q.url)) {
      log(q.method, q.url);
      r.writeHead(404);
      return r.end();
    }
    const body = JSON.parse(b), last = body.messages.at(-1), k = ++n;
    const result = Array.isArray(last?.content) ? last.content.find((x) => x.type === "tool_result") : null;
    const tool = (body.tools ?? []).find((t) => t.name === "mcp__tomada__render_range"), use = !result && !!tool;
    log(result ? "answered: " + S(result.content).slice(0, 700) : use ? "asks for the export" : "no export tool among " + (body.tools ?? []).length);
    const broke = result && (result.is_error || /timed out/i.test(S(result.content)));
    r.writeHead(200, { "content-type": "text/event-stream" });
    const ev = (type, o = {}) => r.write(`event: ${type}\ndata: ${S({ type, ...o })}\n\n`);
    ev("message_start", { message: { id: "m" + k, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } });
    ev("content_block_start", { index: 0, content_block: use ? { type: "tool_use", id: "toolu_" + k, name: tool.name, input: {} } : { type: "text", text: "" } });
    ev("content_block_delta", { index: 0, delta: use ? { type: "input_json_delta", partial_json: S({ project, output: "exports/chat-long.mp4", start: "0", end, overwrite: true, clean: true, frame_hashes: true, loudness_target: -14, peak_ceiling: -1, limiter: true }) } : { type: "text_delta", text: broke ? "The export broke off." : result ? "The film is exported." : "Fine." } });
    ev("content_block_stop", { index: 0 });
    ev("message_delta", { delta: { stop_reason: use ? "tool_use" : "end_turn", stop_sequence: null }, usage: { output_tokens: 1 } });
    ev("message_stop");
    r.end();
  });
}).listen(8766, "127.0.0.1", () => log("listening"));
