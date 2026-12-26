import { LONGEST_CALL_MS, PROVIDER_WAITS_MS } from "../../../../agent-host/events";
import { ENGINE_CONTRACT } from "../engineClient";
import { EngineError, McpClient } from "../mcp";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("McpClient", () => {
  it("initializes, then sends the initialized notification, and exposes serverInfo", async () => {
    const t = new FakeTransport();
    t.responder = (m) => (m.method === "initialize" ? initResult(m.id!) : undefined);
    const mcp = new McpClient(t);
    const info = await mcp.initialize();
    expect(info).toEqual({ name: "tomada", version: "0.0.1", contract: ENGINE_CONTRACT });
    expect(mcp.serverInfo?.contract).toBe(ENGINE_CONTRACT);
    expect(mcp.protocolVersion).toBe("2025-06-18");
    expect(t.sent.map((m) => m.method)).toEqual(["initialize", "notifications/initialized"]);
    expect(t.sent[1]!.id).toBeUndefined();
  });

  it("returns structuredContent of a tool call", async () => {
    const t = new FakeTransport();
    t.responder = (m) => toolResult(m.id!, { revision: 3 });
    const mcp = new McpClient(t);
    await expect(mcp.callTool("edit_apply", { x: 1 })).resolves.toEqual({ revision: 3 });
    expect(t.sent[0]).toMatchObject({ method: "tools/call", params: { name: "edit_apply", arguments: { x: 1 } } });
  });

  it("falls back to the text content and tolerates a trailing CR", async () => {
    const t = new FakeTransport();
    t.responder = (m) => JSON.stringify({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: '{"ok":true}' }], isError: false } }) + "\r";
    await expect(new McpClient(t).callTool("x", {})).resolves.toEqual({ ok: true });
  });

  it("maps a tool refusal to EngineError with the engine's code, message and head", async () => {
    const t = new FakeTransport();
    t.responder = (m) => toolResult(m.id!, { error: { code: "stale_revision", message: "expected_revision 0 is not the tip", head_revision: 4 } }, true);
    const err = await new McpClient(t).callTool("edit_apply", {}).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(EngineError);
    expect(err).toMatchObject({ code: "stale_revision", message: "expected_revision 0 is not the tip", headRevision: 4 });
  });

  it("says plainly that a newer Tomada saved the project", async () => {
    const t = new FakeTransport();
    t.responder = (m) => toolResult(m.id!, { error: { code: "newer_format", message: "written by contract 0.15.0" } }, true);
    await expect(new McpClient(t).callTool("project_status", { detail: "full" })).rejects.toMatchObject({
      code: "newer_format",
      message: "This project was saved by a newer Tomada. Update to open it.",
    });
  });

  it("passes unknown codes through and maps JSON-RPC errors to protocol", async () => {
    const t = new FakeTransport();
    let n = 0;
    t.responder = (m) =>
      n++ === 0 ? toolResult(m.id!, { error: { code: "brand_new", message: "m" } }, true) : { jsonrpc: "2.0", id: m.id, error: { code: -32602, message: "unknown tool" } };
    const mcp = new McpClient(t);
    await expect(mcp.callTool("a", {})).rejects.toMatchObject({ code: "brand_new", message: "m" });
    await expect(mcp.callTool("b", {})).rejects.toMatchObject({ code: "protocol", message: "unknown tool" });
  });

  it("sends one call at a time and matches replies by id", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    const a = mcp.callTool("a", {});
    const b = mcp.callTool("b", {});
    await flush();
    expect(t.sent).toHaveLength(1); // b waits for a
    t.emit(toolResult(t.sent[0]!.id!, "A"));
    await flush();
    expect(t.sent).toHaveLength(2);
    t.emit(toolResult(999, "stray")); // ignored
    t.emit("not json");
    t.emit(toolResult(t.sent[1]!.id!, "B"));
    await expect(a).resolves.toBe("A");
    await expect(b).resolves.toBe("B");
  });

  it("times out a call, tells the engine to stop it, and then carries on", async () => {
    vi.useFakeTimers();
    try {
      const t = new FakeTransport();
      const mcp = new McpClient(t, { timeoutMs: 1000 });
      const a = mcp.callTool("slow", {}).catch((e: unknown) => e);
      await vi.advanceTimersByTimeAsync(1001);
      expect(await a).toMatchObject({ code: "timeout" });
      const slow = t.sent.find((m) => m.method === "tools/call")!;
      expect(t.sent.at(-1)).toMatchObject({ method: "notifications/cancelled", params: { requestId: slow.id } });
      t.responder = (m) => toolResult(m.id!, "next");
      const b = mcp.callTool("next", {});
      await vi.advanceTimersByTimeAsync(0);
      await expect(b).resolves.toBe("next");
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives an agent's call ten minutes, and hours to one that downloads a model or listens to a recording", async () => {
    vi.useFakeTimers();
    try {
      const t = new FakeTransport();
      const mcp = new McpClient(t);
      const after = async (name: string, ms: number) => {
        let said: unknown = null;
        const call = mcp.forward("tools/call", { name, arguments: {} }).catch((e: unknown) => (said = e));
        await vi.advanceTimersByTimeAsync(ms - 1);
        expect(said).toBeNull();
        await vi.advanceTimersByTimeAsync(2);
        await call;
        return said as EngineError;
      };
      expect((await after("render_png", 600_000)).message).toBe("The engine didn’t answer render_png within 600 s.");
      for (const name of ["transcribe", "matte_make"]) expect(await after(name, LONGEST_CALL_MS)).toMatchObject({ code: "timeout", message: expect.stringMatching(/the same call again goes on where it stopped\.$/) });
      expect(PROVIDER_WAITS_MS).toBeGreaterThan(LONGEST_CALL_MS);
    } finally {
      vi.useRealTimers();
    }
  });

  it("passes on what a call carries along, with its own token in it", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    void mcp.forward("tools/call", { name: "edit_undo", _meta: { progressToken: "theirs", "tomada/request": "c/1" } }, undefined, () => {}).catch(() => {});
    await flush();
    const sent = t.sent.at(-1)!;
    expect(sent.params).toEqual({ name: "edit_undo", _meta: { progressToken: sent.id, "tomada/request": "c/1" } });
  });

  it("fails pending and later calls cleanly when the process exits, with the stderr tail", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    const a = mcp.callTool("a", {}).catch((e: unknown) => e);
    await flush();
    t.exit(101, "[tomada] panicked at state.rs\n");
    const err = (await a) as EngineError;
    expect(err.code).toBe("engine_exited");
    expect(err.message).toContain("exit code 101");
    expect(err.message).toContain("panicked at state.rs");
    await expect(mcp.callTool("b", {})).rejects.toMatchObject({ code: "engine_exited" });
  });

  it("rejects a reply that isn't MCP", async () => {
    const t = new FakeTransport();
    t.responder = (m) => ({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: "x" } });
    await expect(new McpClient(t).initialize()).rejects.toMatchObject({ code: "protocol" });
  });
});

describe("progress and cancel (contract 0.20.0)", () => {
  it("asks for progress with the call's id as token, and hands each notice to that call only", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    const seen: unknown[] = [];
    const call = mcp.callTool("render_range", { project: "a.toma" }, { onProgress: (p) => seen.push(p) });
    await flush();
    const sent = t.sent[0]!;
    expect(sent.params).toMatchObject({ name: "render_range", _meta: { progressToken: sent.id } });
    t.emit({ jsonrpc: "2.0", method: "notifications/progress", params: { progressToken: sent.id, progress: 42, total: 100, message: "drawing frames" } });
    t.emit({ jsonrpc: "2.0", method: "notifications/progress", params: { progressToken: 999, progress: 7, total: 100, message: "someone else's" } });
    t.emit(toolResult(sent.id!, { path: "x.mp4" }));
    await call;
    t.emit({ jsonrpc: "2.0", method: "notifications/progress", params: { progressToken: sent.id, progress: 100, total: 100, message: "done" } });
    expect(seen).toEqual([{ percent: 42, stage: "drawing frames" }]);
  });

  it("Cancel sends notifications/cancelled for that call, which then settles with the engine's cancelled", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    const abort = new AbortController();
    const call = mcp.callTool("render_range", {}, { signal: abort.signal }).catch((e: unknown) => e);
    await flush();
    const id = t.sent[0]!.id;
    abort.abort();
    expect(t.sent[1]).toMatchObject({ method: "notifications/cancelled", params: { requestId: id } });
    t.emit(toolResult(id!, { error: { code: "cancelled", message: "render_range was cancelled" } }, true));
    expect(await call).toMatchObject({ code: "cancelled" });
  });

  it("a call cancelled while it waits its turn is never sent", async () => {
    const t = new FakeTransport();
    const mcp = new McpClient(t);
    const first = mcp.callTool("a", {});
    const abort = new AbortController();
    const second = mcp.callTool("b", {}, { signal: abort.signal }).catch((e: unknown) => e);
    abort.abort();
    await flush();
    t.emit(toolResult(t.sent[0]!.id!, {}));
    await first;
    expect(await second).toMatchObject({ code: "cancelled" });
    expect(t.sent.map((m) => m.params?.name ?? m.method)).toEqual(["a"]);
  });
});

