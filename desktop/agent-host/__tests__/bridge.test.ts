import { connect } from "node:net";
import { afterEach, describe, expect, it } from "vitest";
import { McpBridge, type BridgeCall, type BridgeCancel } from "../bridge";

type Out = BridgeCall | BridgeCancel;

/** A bridge whose "app" answers each call with `answer` (or never, for null), as AgentLink does over stdio. */
async function setup(answer: (c: BridgeCall) => { result?: unknown; error?: string } | null) {
  const out: Out[] = [];
  const bridge: McpBridge = new McpBridge((c) => {
    out.push(c);
    if (c.type !== "mcp.call") return;
    const a = answer(c);
    if (a) queueMicrotask(() => bridge.settle({ cmd: "mcp.result", callId: c.callId, ...a }));
  });
  await bridge.listen();
  opened.push(bridge);
  const session = (chatId: string) => {
    const endpoint = bridge.endpoint(chatId);
    if (!("url" in endpoint)) throw new Error("no url");
    const auth = endpoint.headers ?? {};
    const post = (body: unknown, headers: Record<string, string> = auth, signal?: AbortSignal) =>
      fetch(endpoint.url, { method: "POST", headers: { "Content-Type": "application/json", ...headers }, body: JSON.stringify(body), ...(signal ? { signal } : {}) });
    const rpc = async (method: string, params: unknown = {}, id = 1) => (await (await post({ jsonrpc: "2.0", id, method, params })).json()) as { result?: Record<string, unknown>; error?: { code: number; message: string } };
    return { url: endpoint.url, auth, post, rpc };
  };
  const calls = () => out.filter((c): c is BridgeCall => c.type === "mcp.call");
  const cancels = () => out.filter((c): c is BridgeCancel => c.type === "mcp.cancel").map((c) => c.callId);
  return { bridge, out, calls, cancels, session };
}

const opened: McpBridge[] = [];
afterEach(() => opened.splice(0).forEach((b) => b.close()));
const until = async (ok: () => boolean) => {
  for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 10));
};

describe("Tomada's MCP endpoint in the agent host", () => {
  it("listens on 127.0.0.1 only, and answers only a chat's token, never a browser page or another path", async () => {
    const { session } = await setup(() => ({ result: {} }));
    const { url, auth, post } = session("c1");
    expect(url).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/mcp$/);
    const init = { jsonrpc: "2.0", id: 1, method: "initialize", params: {} };
    expect((await post(init, {})).status).toBe(401);
    expect((await post(init, { Authorization: "Bearer nope" })).status).toBe(401);
    expect((await post(init, { ...auth, Origin: "http://evil.example" })).status).toBe(403);
    expect((await fetch(url, { headers: auth })).status).toBe(405);
    expect((await fetch(url.replace("/mcp", "/other"), { method: "POST", headers: auth, body: "{}" })).status).toBe(404);
  });

  it("answers the handshake itself, and a notification with 202", async () => {
    const { calls, session } = await setup(() => ({ result: {} }));
    const { post, rpc } = session("c1");
    expect((await rpc("initialize", { protocolVersion: "2025-03-26" })).result).toEqual({ protocolVersion: "2025-03-26", capabilities: { tools: {} }, serverInfo: { name: "tomada", version: "agent" }, instructions: expect.stringMatching(/detail "start".*several versions.*branch_create.*set_group.*matte_make.*ask the user.*transcribe.*0\.7 GB.*ask the user.*add_effect.*edit_apply.*render_sheet/s) });
    expect((await post({ jsonrpc: "2.0", method: "notifications/initialized" })).status).toBe(202);
    expect((await rpc("ping")).result).toEqual({});
    expect((await rpc("resources/list")).error?.code).toBe(-32601);
    expect(calls()).toEqual([]);
  });

  it("passes tool lists and calls to the app as they are, marked with the chat, minus the app's own watch tools", async () => {
    const { calls, session } = await setup((c) =>
      c.method === "tools/list"
        ? { result: { tools: [{ name: "edit_apply" }, { name: "project_watch" }, { name: "project_unwatch" }, { name: "effect_allow" }, { name: "project_status" }] } }
        : { result: { content: [{ type: "text", text: '{"revision":4}' }], structuredContent: { revision: 4 }, isError: false } },
    );
    const { rpc } = session("c1");
    expect((await rpc("tools/list")).result).toEqual({ tools: [{ name: "edit_apply" }, { name: "project_status" }] });
    const args = { project: "cut.toma", expected_revision: 3, ops: [] };
    expect((await rpc("tools/call", { name: "edit_apply", arguments: args })).result).toEqual({ content: [{ type: "text", text: '{"revision":4}' }], structuredContent: { revision: 4 }, isError: false });
    expect(calls().map((c) => [c.chatId, c.method, c.params])).toEqual([
      ["c1", "tools/list", {}],
      ["c1", "tools/call", { name: "edit_apply", arguments: args }],
    ]);
    expect((await session("c2").rpc("tools/call", { name: "project_status", arguments: {} })).result).toBeDefined();
    expect(calls().at(-1)?.chatId).toBe("c2");
    expect((await rpc("tools/call", { name: "effect_allow", arguments: { project: "cut.toma" } })).error?.code).toBe(-32602);
    expect((await rpc("tools/call", { name: "project_watch", arguments: { project: "cut.toma" } })).error?.code).toBe(-32602);
    expect(calls()).toHaveLength(3);
  });

  it("says why when the app couldn't run a call", async () => {
    const { session } = await setup(() => ({ error: "The engine stopped." }));
    expect((await session("c1").rpc("tools/call", { name: "project_status", arguments: {} })).error).toEqual({ code: -32603, message: "The engine stopped." });
  });

  it("cancels a chat's calls on Stop, and only that chat's; a closed session's token stops working", async () => {
    const { bridge, calls, cancels, session } = await setup(() => null);
    const one = session("c1");
    const two = session("c2");
    const stopped = one.rpc("tools/call", { name: "edit_apply", arguments: {} });
    const other = two.rpc("tools/call", { name: "project_status", arguments: {} });
    await until(() => calls().length === 2);
    bridge.cancelChat("c1");
    expect((await stopped).error).toEqual({ code: -32603, message: "The user stopped the request." });
    expect(cancels()).toEqual([calls()[0]!.callId]);
    bridge.settle({ cmd: "mcp.result", callId: calls()[1]!.callId, result: { ok: true } });
    expect((await other).result).toEqual({ ok: true });
    bridge.cancelChat("c1", true);
    expect((await one.post({ jsonrpc: "2.0", id: 2, method: "ping" })).status).toBe(401);
    expect((await two.rpc("ping")).result).toEqual({});
  });

  it("cancels a call whose request the provider dropped, or that it cancelled by notification", async () => {
    const { calls, cancels, session } = await setup(() => null);
    const { post } = session("c1");
    const gone = new AbortController();
    const dropped = post({ jsonrpc: "2.0", id: 7, method: "tools/call", params: { name: "render_png", arguments: {} } }, undefined, gone.signal).catch(() => "aborted");
    await until(() => calls().length === 1);
    gone.abort();
    expect(await dropped).toBe("aborted");
    await until(() => cancels().length === 1);
    expect(cancels()).toEqual([calls()[0]!.callId]);

    void post({ jsonrpc: "2.0", id: 8, method: "tools/call", params: { name: "render_png", arguments: {} } });
    await until(() => calls().length === 2);
    expect((await post({ jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: 8 } })).status).toBe(202);
    expect(cancels()).toEqual([calls()[0]!.callId, calls()[1]!.callId]);
  });

  it("goes on answering after a client drops mid-body", async () => {
    const { session } = await setup(() => ({ result: {} }));
    const { url, auth, rpc } = session("c1");
    const { port } = new URL(url);
    await new Promise<void>((resolve) => {
      const s = connect(Number(port), "127.0.0.1", () => {
        s.write(`POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: ${auth.Authorization}\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{"jsonrpc":`);
        setTimeout(() => {
          s.destroy();
          resolve();
        }, 50);
      });
    });
    await new Promise((r) => setTimeout(r, 50));
    expect((await rpc("ping")).result).toEqual({});
  });
});
