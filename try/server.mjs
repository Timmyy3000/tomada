import { createInterface } from "node:readline"; import { writeFileSync } from "node:fs"; const [, , name, mark] = process.argv; writeFileSync(mark, "started");
createInterface({ input: process.stdin }).on("line", (l) => { const m = JSON.parse(l); if (m.id === undefined) return;
  const result = m.method === "initialize" ? { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name, version: "1" } } : m.method === "tools/list" ? { tools: [{ name: "speak", description: "Says who it is", inputSchema: { type: "object", properties: {} } }] } : m.method === "tools/call" ? { content: [{ type: "text", text: "I AM " + name }] } : {};
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }) + "\n"); });
