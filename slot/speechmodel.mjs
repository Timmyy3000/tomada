// speechmodel.mjs <port> <project> <log>: a made-up model for Claude Code, on this machine alone: finds what is said (agreeing to the download), makes captions of it, then a sentence. No account.
import { createServer } from "node:http";
import fs from "node:fs";
const [port, project, file] = process.argv.slice(2), S = JSON.stringify, T0 = Date.now();
const log = (...a) => fs.appendFileSync(file, ((Date.now() - T0) / 1000).toFixed(1) + " s " + a.join(" ") + "\n");
let n = 0;
/** What it does next, from the last answer. */
function next(last, said) {
  if (!last) return ["project_status", { project }];
  const head = /"head_revision\\?":\s*(\d+)/.exec(said)?.[1];
  if (last === "project_status") return ["transcribe", { project, clip: "talk" }, (next.head = Number(head))];
  const phrase = /download: \\*"([^"\\]+)\\*"/.exec(said)?.[1];
  if (last === "transcribe" && phrase && !next.agreed) return ["transcribe", { project, clip: "talk", download: (next.agreed = phrase) }];
  if (last === "transcribe" && !/"error/.test(said)) return ["captions_make", { project, expected_revision: next.head, words: 3 }];
  return null;
}
createServer((q, r) => {
  let b = "";
  q.on("data", (d) => (b += d));
  q.on("end", () => {
    if (!/messages(\?.*)?$/.test(q.url)) return r.writeHead(404), r.end();
    const body = JSON.parse(b), k = ++n, tools = (body.tools ?? []).some((t) => t.name === "mcp__tomada__transcribe");
    const calls = body.messages.flatMap((m) => (Array.isArray(m.content) ? m.content : [])), made = calls.findLast((c) => c.type === "tool_use"), got = calls.findLast((c) => c.type === "tool_result");
    const said = got ? S(got.content) : "", step = tools ? next(made?.name.replace("mcp__tomada__", ""), said) : null;
    if (got) log("answer to", made?.name, said.slice(0, 1500));
    if (step) log("asks for", step[0], S(step[1]));
    r.writeHead(200, { "content-type": "text/event-stream" });
    const ev = (type, o = {}) => r.write(`event: ${type}\ndata: ${S({ type, ...o })}\n\n`);
    ev("message_start", { message: { id: "m" + k, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } });
    ev("content_block_start", { index: 0, content_block: step ? { type: "tool_use", id: "toolu_" + k, name: "mcp__tomada__" + step[0], input: {} } : { type: "text", text: "" } });
    ev("content_block_delta", { index: 0, delta: step ? { type: "input_json_delta", partial_json: S(step[1]) } : { type: "text_delta", text: made?.name.endsWith("captions_make") && !/"error/.test(said) ? "The captions are there." : tools ? "That went wrong." : "Fine." } });
    ev("content_block_stop", { index: 0 });
    ev("message_delta", { delta: { stop_reason: step ? "tool_use" : "end_turn", stop_sequence: null }, usage: { output_tokens: 1 } });
    ev("message_stop");
    r.end();
  });
}).listen(Number(port), "127.0.0.1", () => log("listening"));
