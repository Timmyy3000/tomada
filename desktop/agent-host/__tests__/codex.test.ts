import { describe, expect, it } from "vitest";
import { CodexProvider, LOCKED_FEATURES, type CodexProcess } from "../codex";
import type { ProviderEvent } from "../events";

/** A scripted `codex app-server`: answers the session's setup, and lets the test send what Codex would. */
function fakeCodex() {
  const sent: { id?: number; method?: string; params?: Record<string, unknown>; result?: unknown }[] = [];
  let onLine: (l: string) => void = () => {};
  let onClose: (r: string) => void = () => {};
  let killed = false;
  const results: Record<string, unknown> = {
    initialize: { userAgent: "codex", codexHome: "/h", platformFamily: "windows", platformOs: "windows" },
    "config/read": { config: { mcp_servers: { node_repl: { command: "node" }, pencil: { url: "http://x" } } }, origins: {} },
    "thread/start": { thread: { id: "th-1" } },
    "thread/resume": { thread: { id: "th-old" } },
    "turn/start": { turn: { id: "tu-1" } },
    "turn/interrupt": {},
  };
  const proc: CodexProcess = {
    write: (line) => {
      const msg = JSON.parse(line);
      sent.push(msg);
      if (msg.method && msg.id !== undefined && msg.method in results) void Promise.resolve().then(() => onLine(JSON.stringify({ id: msg.id, result: results[msg.method] })));
    },
    onLine: (f) => (onLine = f),
    onClose: (f) => (onClose = f),
    kill: () => (killed = true),
  };
  return {
    proc,
    sent,
    killed: () => killed,
    notify: (method: string, params: unknown) => onLine(JSON.stringify({ method, params })),
    ask: (id: number, method: string, params: unknown) => onLine(JSON.stringify({ id, method, params })),
    close: (reason: string) => onClose(reason),
  };
}

const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

describe("Codex through codex app-server", () => {
  it("starts a read-only thread with no shell and only Tomada's MCP, and maps a turn to the event stream", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", model: "gpt-5.5", mcp: { command: "tomada-mcp", args: ["--root", "C:/work"] } });
    expect(codex.sent.map((m) => m.method)).toEqual(["initialize", "initialized", "config/read", "thread/start"]);
    expect(codex.sent[2]!.params).toEqual({ cwd: "C:/work" });
    const { config, ...thread } = codex.sent[3]!.params as { config: Record<string, unknown> };
    expect(thread).toEqual({ cwd: "C:/work", approvalPolicy: "on-request", sandbox: "read-only", model: "gpt-5.5" });
    expect(config).toMatchObject({
      "features.shell_tool": false,
      "features.unified_exec": false,
      "features.view_image": false,
      "mcp_servers.node_repl.enabled": false,
      "mcp_servers.pencil.enabled": false,
      "mcp_servers.tomada": { command: "tomada-mcp", args: ["--root", "C:/work"] },
    });
    expect(Object.keys(config)).toHaveLength(LOCKED_FEATURES.length + 3);

    const events: ProviderEvent[] = [];
    const done = session.send("Cut the pause", (e) => events.push(e));
    await flush();
    expect(codex.sent.at(-1)).toMatchObject({ method: "turn/start", params: { threadId: "th-1", input: [{ type: "text", text: "Cut the pause", text_elements: [] }] } });
    const on = { threadId: "th-1", turnId: "tu-1" };
    codex.notify("item/agentMessage/delta", { ...on, itemId: "m1", delta: "Cutting it." });
    codex.notify("item/started", { ...on, item: { type: "mcpToolCall", id: "i1", server: "tomada", tool: "edit_apply", status: "inProgress", arguments: { ops: [] } } });
    codex.notify("item/completed", { ...on, item: { type: "mcpToolCall", id: "i1", server: "tomada", tool: "edit_apply", status: "completed", result: { content: [{ type: "text", text: '{"revision": 12}' }] }, error: null } });
    codex.notify("item/completed", { ...on, item: { type: "agentMessage", id: "m1", text: "Cutting it." } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await done;
    expect(events).toEqual([
      { type: "session", sessionId: "th-1" },
      { type: "turn.started", turnId: "tu-1" },
      { type: "text.delta", turnId: "tu-1", text: "Cutting it." },
      { type: "tool.started", turnId: "tu-1", toolId: "i1", name: "edit_apply", server: "tomada", input: { ops: [] } },
      { type: "tool.finished", turnId: "tu-1", toolId: "i1", ok: true },
      { type: "edit.landed", turnId: "tu-1", toolId: "i1", tool: "edit_apply", revision: 12 },
      { type: "turn.done", turnId: "tu-1", status: "completed" },
    ]);
  });

  it("asks the user before a command and answers Codex in its shape", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Look around", (e) => events.push(e));
    await flush();
    codex.ask(90, "item/commandExecution/requestApproval", { threadId: "th-1", turnId: "tu-1", itemId: "c1", command: "dir C:\\Windows" });
    await flush();
    const ask = events.find((e) => e.type === "approval.needed") as Extract<ProviderEvent, { type: "approval.needed" }>;
    expect(ask).toMatchObject({ title: "Run a command", detail: "dir C:\\Windows" });
    session.approve(ask.approvalId, false);
    await flush();
    expect(codex.sent.find((m) => m.id === 90)).toEqual({ id: 90, result: { decision: "decline" } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await done;
  });

  it("interrupts a turn, declining what waits, and ends it as Codex reports", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    codex.ask(91, "item/fileChange/requestApproval", { threadId: "th-1", turnId: "tu-1", itemId: "f1", reason: "write notes.txt" });
    await flush();
    await session.interrupt();
    expect(codex.sent.find((m) => m.id === 91)).toEqual({ id: 91, result: { decision: "decline" } });
    expect(codex.sent.find((m) => m.method === "turn/interrupt")!.params).toEqual({ threadId: "th-1", turnId: "tu-1" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "interrupted" });
  });

  it("fails a turn when app-server goes away, and resumes a thread by id", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", resume: "th-old", mcp: { url: "http://127.0.0.1:7000/mcp" } });
    expect(codex.sent[3]).toMatchObject({ method: "thread/resume", params: { threadId: "th-old", config: { "mcp_servers.tomada": { url: "http://127.0.0.1:7000/mcp" } } } });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    codex.close("codex app-server exited.");
    await done;
    expect(events[0]).toEqual({ type: "session", sessionId: "th-old" });
    expect(events.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: "codex app-server exited." });
    session.close();
    expect(codex.killed()).toBe(true);
  });
});
