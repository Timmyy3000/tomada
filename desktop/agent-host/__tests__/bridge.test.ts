import { afterEach, describe, expect, it } from "vitest";
import { McpBridge, type BridgeCall } from "../bridge";

/** A bridge whose "app" answers each call with `answer`, as AgentLink does over stdio. */
async function setup(answer: (c: BridgeCall) => { result?: unknown; error?: string }) {
  const calls: BridgeCall[] = [];
  const bridge: McpBridge = new McpBridge((c) => {
    calls.push(c);
    queueMicrotask(() => bridge.settle({ cmd: "mcp.result", callId: c.callId, ...answer(c) }));
  });
  const endpoint = await bridge.listen();
  if (!("url" in endpoint)) throw new Error("no url");
  const auth = endpoint.headers ?? {};
  opened.push(bridge);
  const post = (body: unknown, headers: Record<string, string> = auth) =>
    fetch(endpoint.url, { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream", ...headers }, body: JSON.stringify(body) });
  const rpc = async (method: string, params: unknown = {}) => (await (await post({ jsonrpc: "2.0", id: 1, method, params })).json()) as { result?: Record<string, unknown>; error?: { code: number; message: string } };
  return { calls, endpoint, auth, post, rpc };
}

const opened: McpBridge[] = [];
afterEach(() => opened.splice(0).forEach((b) => b.close()));

describe("Tomada's MCP endpoint in the agent host", () => {
  it("listens on 127.0.0.1 only, and answers only its token, never a browser page or another path", async () => {
    const { endpoint, auth, post } = await setup(() => ({ result: {} }));
    expect(endpoint).toMatchObject({ url: expect.stringMatching(/^http:\/\/127\.0\.0\.1:\d+\/mcp$/) });
    const init = { jsonrpc: "2.0", id: 1, method: "initialize", params: {} };
    expect((await post(init, {})).status).toBe(401);
    expect((await post(init, { Authorization: "Bearer nope" })).status).toBe(401);
    expect((await post(init, { ...auth, Origin: "http://evil.example" })).status).toBe(403);
    expect((await fetch(endpoint.url, { headers: auth })).status).toBe(405);
    expect((await fetch(endpoint.url.replace("/mcp", "/other"), { method: "POST", headers: auth, body: "{}" })).status).toBe(404);
  });

  it("answers the handshake itself, and a notification with 202", async () => {
    const { calls, post, rpc } = await setup(() => ({ result: {} }));
    expect((await rpc("initialize", { protocolVersion: "2025-03-26" })).result).toEqual({ protocolVersion: "2025-03-26", capabilities: { tools: {} }, serverInfo: { name: "tomada", version: "agent" } });
    expect((await post({ jsonrpc: "2.0", method: "notifications/initialized" })).status).toBe(202);
    expect((await rpc("ping")).result).toEqual({});
    expect((await rpc("resources/list")).error?.code).toBe(-32601);
    expect(calls).toEqual([]);
  });

  it("passes tool lists and calls to the app as they are, minus the app's own watch tools", async () => {
    const { calls, rpc } = await setup((c) =>
      c.method === "tools/list"
        ? { result: { tools: [{ name: "edit_apply" }, { name: "project_watch" }, { name: "project_unwatch" }, { name: "project_status" }] } }
        : { result: { content: [{ type: "text", text: '{"revision":4}' }], structuredContent: { revision: 4 }, isError: false } },
    );
    expect((await rpc("tools/list")).result).toEqual({ tools: [{ name: "edit_apply" }, { name: "project_status" }] });
    const args = { project: "cut.toma", expected_revision: 3, ops: [] };
    expect((await rpc("tools/call", { name: "edit_apply", arguments: args })).result).toEqual({ content: [{ type: "text", text: '{"revision":4}' }], structuredContent: { revision: 4 }, isError: false });
    expect(calls.map((c) => [c.method, c.params])).toEqual([
      ["tools/list", {}],
      ["tools/call", { name: "edit_apply", arguments: args }],
    ]);
    expect((await rpc("tools/call", { name: "project_watch", arguments: { project: "cut.toma" } })).error?.code).toBe(-32602);
    expect(calls).toHaveLength(2);
  });

  it("says why when the app couldn't run a call", async () => {
    const { rpc } = await setup(() => ({ error: "The engine stopped." }));
    expect((await rpc("tools/call", { name: "project_status", arguments: {} })).error).toEqual({ code: -32603, message: "The engine stopped." });
  });
});
