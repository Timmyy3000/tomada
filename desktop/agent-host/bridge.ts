import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { McpEndpoint } from "./events";

/*
 * Tomada's MCP as the agent's providers reach it: a local endpoint (Streamable HTTP, JSON replies) on 127.0.0.1, with
 * a random token per chat session, whose tool calls go over the host's stdout to the app, which runs them on an
 * engine of its own and answers with an mcp.result command. The host never runs the engine itself.
 *
 * Every call belongs to the chat whose token it came with, so a Stop, a close or a reopen of that chat cancels its
 * calls (mcp.cancel to the app), as does the provider dropping the request or sending notifications/cancelled.
 */

/** A tool request the app runs on its engine, for the chat whose session made it. */
export type BridgeCall = { type: "mcp.call"; callId: string; chatId: string; method: "tools/list" | "tools/call"; params: unknown };
/** A call the app must stop: not sent if it is still queued, cancelled in the engine if it is running. */
export type BridgeCancel = { type: "mcp.cancel"; callId: string };
/** The app's answer: the engine's MCP result as it is, or why it couldn't run. */
export type BridgeResult = { cmd: "mcp.result"; callId: string; result?: unknown; error?: string };

/** Engine tools for an app's own session, not for an agent. Whether a stranger's effects may run, and which projects come in from elsewhere, is the person's to say. */
const HIDDEN = new Set(["project_watch", "project_unwatch", "effect_allow", "footage_copy"]);
/** What a provider is told of the tools before it has seen any: the names of things people ask for, and what to ask them first. */
const INSTRUCTIONS =
  "Tomada edits the video project open in the app. Read project_status with detail \"start\" before the first edit: it says what the project holds, and which fonts and effects there are; detail \"full\" has every setting. Every edit names the revision it was made on. " +
  "The film can have several versions, which the tools call branches. The app shows one of them, and each edit in it as soon as it is committed: work on that one, in steps the user can follow. Each message says which it is, and your calls are for it unless you name another with branch. " +
  "Only when they ask for another version, or a new branch: branch_create from the revision of the open one, with a title in their words. Wait for its reply, then go on in it. Every other version stays as it is, and nothing merges two of them: say so if they expect it. " +
  "Before you plan a new film, read guide topic style: it sends you to styles taken from real films. In a new film, and at each cut you make yourself, choose how one shot leads to the next, without being asked. Leave the cuts that are there as they are, unless the user asks. " +
  "Besides cutting video and sound you can: put text and vector graphics on the timeline with a start and duration, over the footage or behind it (add_text, add_vector, set_layer), and move, scale, turn and fade them with keyframes. For the font of a text use the user's, or the bundled one: asset_import with path \"DM Sans\" (or \"DM Sans 700\") and kind font. You can also " +
  "keep graphics that belong together in a group and animate them as one (group, set_group, move_group). A group's keyframes are for moving several things together: movement and fades of a single title belong on the text itself, on its glow or shadow layer too, because the user can't drag what an animated group carries. You can also show part of a clip through a shape or a matte (set_mask); " +
  "cut people out of a video, for words behind a person or a soft background (matte_make, then set_mask); it needs a download of about 140 MB the first time, so ask the user before you agree to it; " +
  "make 3D shots with Blender from a script, with a clear background, and change them later (guide shots, then shot_make); it needs a download of 200 to 340 MB the first time and a finished shot can take minutes or hours, so ask the user and tell them that first; " +
  "find what is said, word by word with times, to cut by, to caption or to take out ums and long pauses (transcribe, then captions_make or speech_tighten); it needs a download of about 0.7 GB the first time, so ask the user before that too; " +
  "change colour with colour_adjust and add or write effects (effect_list, effect_create, add_effect), on clips and on text and graphics; hide and lock tracks and layers; and make captions. " +
  "The layers in edit_apply's reply say where each changed text or graphic came to lie, and in leaves which edges of the picture it goes past: read them first. Then look at your work before you say it is done: render_sheet shows many moments in one picture, render_png one frame. Some of this the app shows but can't change by hand yet, so say in your answer what you made and where.";
const PROTOCOL = "2025-06-18";
const MAX_BODY = 16 * 1024 * 1024;

type Rpc = { jsonrpc?: string; id?: string | number | null; method?: unknown; params?: unknown };
interface Waiting {
  chatId: string;
  /** The provider's JSON-RPC id, which notifications/cancelled names. */
  rpcId: string;
  resolve: (r: unknown) => void;
  reject: (e: Error) => void;
}

export class McpBridge {
  private next = 1;
  private readonly waiting = new Map<string, Waiting>();
  /** Each live token and the chat it belongs to. */
  private readonly tokens = new Map<string, string>();
  private server: Server | null = null;
  private url = "";

  constructor(private readonly out: (c: BridgeCall | BridgeCancel) => void) {}

  /** Starts listening on a free local port. */
  async listen(): Promise<void> {
    const server = (this.server = createServer((req, res) => {
      // A client that drops mid-request makes the read throw: that request ends, the host goes on.
      this.serve(req, res).catch(() => {
        if (!res.headersSent) res.writeHead(400);
        res.end();
      });
    }));
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    this.url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/mcp`;
  }

  /** The endpoint a chat's session is given: its own token, so its calls can be told apart and stopped. */
  endpoint(chatId: string): McpEndpoint {
    const token = randomBytes(24).toString("hex");
    this.tokens.set(token, chatId);
    return { url: this.url, headers: { Authorization: `Bearer ${token}` } };
  }

  /** Stops the chat's calls (Stop). With `revoke`, its tokens stop working too (the session closed or reopened). */
  cancelChat(chatId: string, revoke = false): void {
    for (const [callId, w] of [...this.waiting]) if (w.chatId === chatId) this.cancel(callId, "The user stopped the request.");
    if (revoke) for (const [token, chat] of [...this.tokens]) if (chat === chatId) this.tokens.delete(token);
  }

  /** An answer from the app. Unknown or cancelled ids are ignored. */
  settle(r: BridgeResult): void {
    const callId = String(r.callId);
    const w = this.waiting.get(callId);
    if (!w) return;
    this.waiting.delete(callId);
    if (typeof r.error === "string") w.reject(new Error(r.error));
    else w.resolve(r.result);
  }

  /** One JSON-RPC message from a chat's provider: its reply, or null for a notification. `signal`: the request went away. */
  async answer(m: Rpc, chatId: string, signal?: AbortSignal): Promise<object | null> {
    if (m === null || typeof m !== "object" || Array.isArray(m)) return { jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid request." } };
    const params = (m.params && typeof m.params === "object" ? m.params : {}) as Record<string, unknown>;
    if (m.id === undefined || m.id === null) {
      if (m.method === "notifications/cancelled") {
        for (const [callId, w] of [...this.waiting]) if (w.chatId === chatId && w.rpcId === String(params.requestId)) this.cancel(callId, "The agent cancelled the call.");
      }
      return null;
    }
    const id = m.id;
    const ok = (result: unknown) => ({ jsonrpc: "2.0", id, result });
    const fail = (code: number, message: string) => ({ jsonrpc: "2.0", id, error: { code, message } });
    const call = (method: BridgeCall["method"]) => this.call(chatId, String(id), method, params, signal);
    try {
      switch (m.method) {
        case "initialize":
          return ok({ protocolVersion: typeof params.protocolVersion === "string" ? params.protocolVersion : PROTOCOL, capabilities: { tools: {} }, serverInfo: { name: "tomada", version: "agent" }, instructions: INSTRUCTIONS });
        case "ping":
          return ok({});
        case "tools/list": {
          const r = (await call("tools/list")) as { tools?: { name?: unknown }[] } | null;
          return ok({ ...r, tools: (r?.tools ?? []).filter((t) => !HIDDEN.has(String(t.name))) });
        }
        case "tools/call":
          if (HIDDEN.has(String(params.name))) return fail(-32602, `Unknown tool ${String(params.name)}.`);
          return ok(await call("tools/call"));
        default:
          return fail(-32601, `Method not found: ${String(m.method)}.`);
      }
    } catch (e) {
      return fail(-32603, e instanceof Error ? e.message : String(e));
    }
  }

  close(): void {
    this.server?.close();
    for (const callId of [...this.waiting.keys()]) this.cancel(callId, "The agent host is closing.");
    this.tokens.clear();
  }

  private call(chatId: string, rpcId: string, method: BridgeCall["method"], params: unknown, signal?: AbortSignal): Promise<unknown> {
    const callId = `m${this.next++}`;
    return new Promise((resolve, reject) => {
      if (signal?.aborted) return reject(new Error("The request was dropped."));
      this.waiting.set(callId, { chatId, rpcId, resolve, reject });
      signal?.addEventListener("abort", () => this.cancel(callId, "The request was dropped."), { once: true });
      this.out({ type: "mcp.call", callId, chatId, method, params });
    });
  }

  private cancel(callId: string, reason: string): void {
    const w = this.waiting.get(callId);
    if (!w) return;
    this.waiting.delete(callId);
    this.out({ type: "mcp.cancel", callId });
    w.reject(new Error(reason));
  }

  /** The chat a request's token belongs to, or null. */
  private chatOf(req: IncomingMessage): string | null {
    const given = Buffer.from(req.headers.authorization ?? "");
    for (const [token, chatId] of this.tokens) {
      const want = Buffer.from(`Bearer ${token}`);
      if (given.length === want.length && timingSafeEqual(given, want)) return chatId;
    }
    return null;
  }

  private async serve(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const send = (status: number, body?: object) => {
      res.writeHead(status, body ? { "Content-Type": "application/json" } : {});
      res.end(body ? JSON.stringify(body) : undefined);
    };
    // A browser page always sends Origin; the providers' MCP clients don't. The token covers the rest.
    if (req.headers.origin) return send(403);
    const chatId = this.chatOf(req);
    if (chatId === null) return send(401);
    if ((req.url ?? "").split("?")[0] !== "/mcp") return send(404);
    if (req.method !== "POST") {
      res.setHeader("Allow", "POST");
      return send(405);
    }
    let size = 0;
    const chunks: Buffer[] = [];
    for await (const chunk of req as AsyncIterable<Buffer>) {
      size += chunk.length;
      if (size > MAX_BODY) {
        send(413);
        req.destroy();
        return;
      }
      chunks.push(chunk);
    }
    let msg: Rpc;
    try {
      msg = JSON.parse(Buffer.concat(chunks).toString("utf8")) as Rpc;
    } catch {
      return send(400, { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error." } });
    }
    // The provider gave up on the request (closed it before the answer): its call stops too.
    const gone = new AbortController();
    res.on("close", () => {
      if (!res.writableFinished) gone.abort();
    });
    const reply = await this.answer(msg, chatId, gone.signal);
    if (gone.signal.aborted) return;
    if (reply === null) return send(202);
    send(200, reply);
  }
}
