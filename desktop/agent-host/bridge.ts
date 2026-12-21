import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { McpEndpoint } from "./events";

/*
 * Tomada's MCP as the agent's providers reach it: a local endpoint (Streamable HTTP, JSON replies) on 127.0.0.1 with
 * a random token, whose tool calls go over the host's stdout to the app, which runs them on an engine of its own and
 * answers with an mcp.result command. The host never runs the engine itself.
 */

/** A tool request the app runs on its engine. */
export type BridgeCall = { type: "mcp.call"; callId: string; method: "tools/list" | "tools/call"; params: unknown };
/** The app's answer: the engine's MCP result as it is, or why it couldn't run. */
export type BridgeResult = { cmd: "mcp.result"; callId: string; result?: unknown; error?: string };

/** Engine tools for an app's own session, not for an agent. */
const HIDDEN = new Set(["project_watch", "project_unwatch"]);
const PROTOCOL = "2025-06-18";
const MAX_BODY = 16 * 1024 * 1024;

type Rpc = { jsonrpc?: string; id?: string | number | null; method?: unknown; params?: unknown };

export class McpBridge {
  private next = 1;
  private readonly waiting = new Map<string, { resolve: (r: unknown) => void; reject: (e: Error) => void }>();
  private readonly token = randomBytes(24).toString("hex");
  private server: Server | null = null;

  constructor(private readonly out: (c: BridgeCall) => void) {}

  /** An answer from the app. Unknown ids are ignored. */
  settle(r: BridgeResult): void {
    const callId = String(r.callId);
    const w = this.waiting.get(callId);
    if (!w) return;
    this.waiting.delete(callId);
    if (typeof r.error === "string") w.reject(new Error(r.error));
    else w.resolve(r.result);
  }

  /** One JSON-RPC message from a provider: its reply, or null for a notification. */
  async answer(m: Rpc): Promise<object | null> {
    if (m === null || typeof m !== "object" || Array.isArray(m)) return { jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid request." } };
    if (m.id === undefined || m.id === null) return null;
    const id = m.id;
    const ok = (result: unknown) => ({ jsonrpc: "2.0", id, result });
    const fail = (code: number, message: string) => ({ jsonrpc: "2.0", id, error: { code, message } });
    const params = (m.params && typeof m.params === "object" ? m.params : {}) as Record<string, unknown>;
    try {
      switch (m.method) {
        case "initialize":
          return ok({ protocolVersion: typeof params.protocolVersion === "string" ? params.protocolVersion : PROTOCOL, capabilities: { tools: {} }, serverInfo: { name: "tomada", version: "agent" } });
        case "ping":
          return ok({});
        case "tools/list": {
          const r = (await this.call("tools/list", params)) as { tools?: { name?: unknown }[] } | null;
          return ok({ ...r, tools: (r?.tools ?? []).filter((t) => !HIDDEN.has(String(t.name))) });
        }
        case "tools/call":
          if (HIDDEN.has(String(params.name))) return fail(-32602, `Unknown tool ${String(params.name)}.`);
          return ok(await this.call("tools/call", params));
        default:
          return fail(-32601, `Method not found: ${String(m.method)}.`);
      }
    } catch (e) {
      return fail(-32603, e instanceof Error ? e.message : String(e));
    }
  }

  /** Starts listening on a free local port: the endpoint every session is given. */
  async listen(): Promise<McpEndpoint> {
    const server = (this.server = createServer((req, res) => void this.serve(req, res)));
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address() as AddressInfo;
    return { url: `http://127.0.0.1:${port}/mcp`, headers: { Authorization: `Bearer ${this.token}` } };
  }

  close(): void {
    this.server?.close();
    for (const w of this.waiting.values()) w.reject(new Error("The agent host is closing."));
    this.waiting.clear();
  }

  private call(method: BridgeCall["method"], params: unknown): Promise<unknown> {
    const callId = `m${this.next++}`;
    return new Promise((resolve, reject) => {
      this.waiting.set(callId, { resolve, reject });
      this.out({ type: "mcp.call", callId, method, params });
    });
  }

  private authorized(req: IncomingMessage): boolean {
    const given = Buffer.from(req.headers.authorization ?? "");
    const want = Buffer.from(`Bearer ${this.token}`);
    return given.length === want.length && timingSafeEqual(given, want);
  }

  private async serve(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const send = (status: number, body?: object) => {
      res.writeHead(status, body ? { "Content-Type": "application/json" } : {});
      res.end(body ? JSON.stringify(body) : undefined);
    };
    // A browser page always sends Origin; the providers' MCP clients don't. The token covers the rest.
    if (req.headers.origin) return send(403);
    if (!this.authorized(req)) return send(401);
    if ((req.url ?? "").split("?")[0] !== "/mcp") return send(404);
    if (req.method !== "POST") {
      res.setHeader("Allow", "POST");
      return send(405);
    }
    let size = 0;
    const chunks: Buffer[] = [];
    for await (const chunk of req as AsyncIterable<Buffer>) {
      size += chunk.length;
      if (size > MAX_BODY) return send(413);
      chunks.push(chunk);
    }
    let msg: Rpc;
    try {
      msg = JSON.parse(Buffer.concat(chunks).toString("utf8")) as Rpc;
    } catch {
      return send(400, { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error." } });
    }
    const reply = await this.answer(msg);
    if (reply === null) return send(202);
    send(200, reply);
  }
}
