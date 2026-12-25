// model.mjs: a made-up model for Codex, on this machine alone: one edit through Tomada's tools, then a sentence. No account, nothing leaves.
import { createServer } from "node:http";
import { zstdDecompressSync, gunzipSync } from "node:zlib";
import fs from "node:fs";
const S = JSON.stringify, log = (...a) => fs.appendFileSync("C:/out/model.txt", a.join(" ") + "\r\n");
const [project, id, words] = process.argv.slice(2);
const code = `const un = (r) => r.structuredContent ?? JSON.parse(r.content[0].text);
const G = tools.mcp__tomada__guide, topics = G ? (await G({})).content[0].text : "no guide", trouble = G ? (await G({ topic: "trouble" })).content[0].text : "";
const s = un(await tools.mcp__tomada__project_status({ project: ${S(project)}, detail: "full" }));
const r = await tools.mcp__tomada__edit_apply({ project: ${S(project)}, expected_revision: s.head_revision, ops: [{ op: "update_text", id: ${S(id)}, text: ${S(words)} }] });
text("GUIDE: " + topics.slice(0, 260) + " | TROUBLE: " + trouble.length + " characters " + trouble.slice(0, 120)); text("OTHER TOOLS: " + ALL_TOOLS.map((t) => t.name).filter((n) => !/^mcp__tomada__/.test(n)).join(" ") + " RESULT " + JSON.stringify(r).slice(0, 600));`;
let n = 0;
const srv = createServer((q, r) => {
  const c = [];
  q.on("data", (d) => c.push(d));
  q.on("end", () => {
    let b = Buffer.concat(c);
    const enc = q.headers["content-encoding"];
    if (enc === "zstd") b = zstdDecompressSync(b);
    else if (enc === "gzip") b = gunzipSync(b);
    log(q.method, q.url, b.length);
    if (!/responses$/.test(q.url)) {
      r.writeHead(404);
      return r.end();
    }
    const body = JSON.parse(b.toString()), input = body.input ?? [];
    const out = input.findLastIndex((x) => /_output$/.test(x.type)), asked = input.findLastIndex((x) => x.role === "user");
    const tools = [...(body.tools ?? []), ...input.filter((x) => x.type === "additional_tools").flatMap((x) => x.tools)].flatMap((t) => (t.tools ? t.tools.map((u) => u.name) : [t.name ?? t.type]));
    log("model", body.model, "offered:", tools.join(" "));
    if (out > asked) log("answered:", S(input[out].output).slice(0, 2400));
    r.writeHead(200, { "content-type": "text/event-stream" });
    const ev = (t, o) => r.write(`event: ${t}\ndata: ${S({ type: t, ...o })}\n\n`), k = ++n;
    ev("response.created", { response: { id: "r" + k } });
    if (out > asked) {
      // As the real one does: the words in pieces, before the whole.
      ev("response.output_item.added", { output_index: 0, item: { type: "message", id: "m" + k, role: "assistant", content: [] } });
      for (const w of ["The words ", "on screen ", "are new."]) ev("response.output_text.delta", { item_id: "m" + k, output_index: 0, content_index: 0, delta: w });
    }
    ev("response.output_item.done", {
      output_index: 0,
      item: out > asked
        ? { type: "message", id: "m" + k, role: "assistant", content: [{ type: "output_text", text: "The words on screen are new." }] }
        : { type: "custom_tool_call", id: "i" + k, call_id: "call" + k, name: "exec", namespace: "functions", input: code },
    });
    ev("response.completed", { response: { id: "r" + k, usage: { input_tokens: 10, input_tokens_details: null, output_tokens: 5, output_tokens_details: null, total_tokens: 15 } } });
    r.end();
  });
});
srv.on("upgrade", (q, s) => {
  log("upgrade refused", q.url);
  s.end("HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
});
srv.listen(8765, "127.0.0.1", () => log("listening"));
