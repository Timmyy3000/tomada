import { LONGEST_CALL_MS } from "../../../agent-host/events";
import { note } from "../host/note";
import { version } from "../../../package.json";
import type { LackingOriginal } from "../client";
import type { LineTransport } from "./transport";

/**
 * Codes the engine returns in a tool error (`{"error": {code, message}}`),
 * plus the ones this client adds for transport failures:
 * - "protocol": the server answered with a JSON-RPC error or a reply we can't read
 * - "timeout": no answer in time; the call may still complete in the engine
 * - "engine_exited": the process ended; the message carries its stderr tail
 */
export type EngineErrorCode =
  | "stale_revision"
  | "invalid_op"
  | "batch_conflict"
  | "nothing_to_undo"
  | "nothing_to_redo"
  | "newer_format"
  | "not_found"
  | "unsafe_path"
  | "invalid_request"
  | "corrupt"
  | "io"
  | "render"
  | "media"
  | "no_space"
  | "out_of_memory"
  | "effect_not_allowed"
  | "unsupported"
  | "protocol"
  | "timeout"
  | "engine_exited"
  | "cancelled";

export class EngineError extends Error {
  /** Unknown codes from a newer engine are passed through as-is. */
  readonly code: EngineErrorCode | (string & {});
  /** Set on stale_revision: the head to plan the next edit against. */
  readonly headRevision?: number;
  /** Set on a refused project copy: the originals it needs that are missing or changed. */
  originals?: LackingOriginal[];
  /** Words this client wrote for people (not the engine's): shown as they are, with no Details. */
  own?: true;

  /** A refusal this client words itself, under an engine code. */
  static own(code: EngineErrorCode | (string & {}), message: string): EngineError {
    const e = new EngineError(code, message);
    e.own = true;
    return e;
  }

  constructor(code: EngineErrorCode | (string & {}), message: string, headRevision?: number) {
    super(message);
    this.name = "EngineError";
    this.code = code;
    if (headRevision !== undefined) this.headRevision = headRevision;
  }
}

export interface ServerInfo {
  name: string;
  version: string;
  /** Contract version, e.g. "0.10.0". Absent on servers that don't report it. */
  contract?: string;
}

/** MCP protocol revision this client asks for; the server answers with its choice. */
export const PROTOCOL_VERSION = "2025-06-18";
export const DEFAULT_TIMEOUT_MS = 30_000;
/** An agent's tool call may render or measure a long timeline. */
const AGENT_CALL_MS = 10 * 60_000;
/** These can take far longer: the first use downloads a model, then they go through a whole recording. Both keep what they have done. */
const LONG_CALLS = new Set(["transcribe", "matte_make", "shot_make"]);

/** One progress notice for a call (contract 0.20.0): a percent, and what the engine is doing now. */
export interface Progress {
  percent: number;
  stage: string;
}

/** Per-call extras: progress notices, and a signal that asks the engine to stop the call. */
export interface CallOptions {
  timeoutMs?: number;
  onProgress?: (p: Progress) => void;
  /** Aborting sends notifications/cancelled; the call still settles with the engine's `cancelled` error. */
  signal?: AbortSignal;
  /** The whole result, before what is structured of it is taken. */
  result?: (r: Record<string, unknown>) => void;
}

interface Pending {
  resolve: (v: unknown) => void;
  reject: (e: EngineError) => void;
  timer: ReturnType<typeof setTimeout>;
}

type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * A minimal MCP client over a line transport: initialize, tools/call, and the
 * server's notifications (0.17 project_watch). One instance per engine process.
 */
export class McpClient {
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private progress = new Map<number, (p: Progress) => void>();
  private exited: EngineError | null = null;
  private info: ServerInfo | null = null;
  private protocol: string | null = null;
  private queue: Promise<void> = Promise.resolve();
  private ended!: () => void;
  /** Receives each server notification (a line with a method and no id), such as notifications/tomada/revision. */
  onNotification: ((method: string, params: unknown) => void) | null = null;
  /** Settles when the engine process has ended (its files are released). */
  readonly exitedPromise = new Promise<void>((resolve) => (this.ended = resolve));

  constructor(
    private readonly transport: LineTransport,
    private readonly options: { timeoutMs?: number; clientName?: string; clientVersion?: string } = {},
  ) {
    transport.onLine((line) => this.receive(line));
    transport.onExit((code, tail) => this.handleExit(code, tail));
  }

  /** Server name, version and contract, after `initialize`. */
  get serverInfo(): ServerInfo | null {
    return this.info;
  }

  get protocolVersion(): string | null {
    return this.protocol;
  }

  /** Handshake: `initialize`, then the `notifications/initialized` notification. */
  async initialize(): Promise<ServerInfo> {
    const result = await this.request("initialize", {
      protocolVersion: PROTOCOL_VERSION,
      capabilities: {},
      clientInfo: { name: this.options.clientName ?? "tomada-desktop", version: this.options.clientVersion ?? version },
    });
    if (!isObj(result) || !isObj(result.serverInfo)) throw new EngineError("protocol", "The engine’s initialize reply has no serverInfo.");
    const s = result.serverInfo;
    this.info = {
      name: String(s.name ?? ""),
      version: String(s.version ?? ""),
      ...(typeof s.contract === "string" ? { contract: s.contract } : {}),
    };
    this.protocol = typeof result.protocolVersion === "string" ? result.protocolVersion : null;
    this.write({ jsonrpc: "2.0", method: "notifications/initialized" });
    return this.info;
  }

  /**
   * Call a tool and return its structured result. A tool error becomes an
   * EngineError with the engine's code; nothing is retried.
   */
  async callTool<T = unknown>(name: string, args: Json, options: number | CallOptions = {}): Promise<T> {
    const opts = typeof options === "number" ? { timeoutMs: options } : options;
    const result = await this.request("tools/call", { name, arguments: args }, opts);
    if (!isObj(result)) throw new EngineError("protocol", `${name}: the engine sent no result.`);
    opts.result?.(result);
    let body: unknown = result.structuredContent;
    if (body === undefined) {
      // Fall back to the text content, which carries the same JSON.
      const first = Array.isArray(result.content) ? result.content[0] : undefined;
      const text = isObj(first) && typeof first.text === "string" ? first.text : undefined;
      try {
        body = text === undefined ? undefined : JSON.parse(text);
      } catch {
        body = undefined;
      }
    }
    if (result.isError === true) {
      const error = toolError(name, body);
      // The code alone: its words can name files.
      note(`engine error: ${error.code} in ${name}`);
      throw error;
    }
    if (body === undefined) throw new EngineError("protocol", `${name}: the engine’s reply has no content.`);
    return body as T;
  }

  /** Call a tool that answers with a picture, and return that. */
  async picture(name: string, args: Json): Promise<Blob> {
    let found: unknown;
    await this.callTool(name, args, { result: (r) => (found = Array.isArray(r.content) ? r.content.find((c) => isObj(c) && c.type === "image") : undefined) });
    if (!isObj(found) || typeof found.data !== "string") throw new EngineError("protocol", `${name}: the engine’s reply has no picture.`);
    return new Blob([Uint8Array.from(atob(found.data), (c) => c.charCodeAt(0))], { type: String(found.mimeType) });
  }

  /**
   * A tools/list or tools/call passed on as it is, for an agent's MCP client (agent-host/bridge.ts): the engine's
   * result unchanged, a tool error included (isError), so the agent reads it as the engine wrote it.
   */
  async forward(method: "tools/list" | "tools/call", params: unknown, signal?: AbortSignal, onProgress?: (p: Progress) => void): Promise<unknown> {
    const call = isObj(params) ? params : {};
    const long = method === "tools/call" && LONG_CALLS.has(String(call.name));
    try {
      return await this.request(method, call, { timeoutMs: long ? LONGEST_CALL_MS : AGENT_CALL_MS, ...(signal ? { signal } : {}), ...(onProgress && method === "tools/call" ? { onProgress } : {}) });
    } catch (e) {
      if (!long || !(e instanceof EngineError) || e.code !== "timeout") throw e;
      throw new EngineError("timeout", `${e.message} It was stopped, and what it has done is kept: the same call again goes on where it stopped.`);
    }
  }

  /** When its last call was answered or given up, or when it was made. */
  private settled = Date.now();

  /** How long (ms) it has had nothing to do; 0 while a call waits for its answer. */
  get idle(): number {
    return this.pending.size > 0 ? 0 : Date.now() - this.settled;
  }

  close(): void {
    this.transport.close();
  }

  /**
   * The engine answers one call at a time, in order, so calls are queued:
   * each is sent when the previous one has settled. The timeout runs from
   * the moment a call is sent.
   */
  private request(method: string, params: Json, opts: CallOptions = {}): Promise<unknown> {
    const run = this.queue.then(() => this.send(method, params, opts));
    this.queue = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }

  private send(method: string, params: Json, { timeoutMs, onProgress, signal }: CallOptions): Promise<unknown> {
    if (this.exited) return Promise.reject(this.exited);
    // Cancelled while it waited its turn: never sent, so there's nothing for the engine to stop.
    if (signal?.aborted) return Promise.reject(new EngineError("cancelled", "Cancelled before it started."));
    const id = this.nextId++;
    const ms = timeoutMs ?? this.options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
    const cancel = () => this.write({ jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: id, reason: "The user cancelled." } });
    const done = () => {
      this.settled = Date.now();
      this.progress.delete(id);
      signal?.removeEventListener("abort", cancel);
    };
    return new Promise<unknown>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        // The engine stops it too: otherwise it runs on, and every later call waits behind it.
        cancel();
        note(`engine error: no answer within ${Math.round(ms / 1000)} s`);
        reject(new EngineError("timeout", `The engine didn’t answer ${method === "tools/call" ? String(params.name) : method} within ${Math.round(ms / 1000)} s.`));
      }, ms);
      this.pending.set(id, { resolve, reject, timer });
      if (onProgress) this.progress.set(id, onProgress);
      signal?.addEventListener("abort", cancel, { once: true });
      this.write({ jsonrpc: "2.0", id, method, params: onProgress ? { ...params, _meta: { ...(isObj(params._meta) ? params._meta : {}), progressToken: id } } : params });
    }).finally(done);
  }

  private write(msg: Json) {
    this.transport.send(JSON.stringify(msg));
  }

  private receive(line: string) {
    const text = line.trim(); // tolerate a trailing \r
    if (!text) return;
    let msg: unknown;
    try {
      msg = JSON.parse(text);
    } catch {
      return; // not ours to interpret; stdout carries only protocol messages
    }
    if (isObj(msg) && typeof msg.method === "string" && msg.id === undefined) {
      if (msg.method === "notifications/progress" && isObj(msg.params)) {
        const { progressToken, progress, total, message } = msg.params;
        const to = typeof progressToken === "number" ? this.progress.get(progressToken) : undefined;
        if (to && typeof progress === "number") to({ percent: Math.round((progress / (typeof total === "number" && total > 0 ? total : 100)) * 100), stage: typeof message === "string" ? message : "" });
        return;
      }
      this.onNotification?.(msg.method, msg.params);
      return;
    }
    if (!isObj(msg) || typeof msg.id !== "number") return; // server requests are ignored
    const p = this.pending.get(msg.id);
    if (!p) return; // late answer after a timeout
    this.pending.delete(msg.id);
    clearTimeout(p.timer);
    if (isObj(msg.error)) {
      p.reject(new EngineError("protocol", String(msg.error.message ?? "JSON-RPC error")));
    } else {
      p.resolve(msg.result);
    }
  }

  private handleExit(code: number | null, stderrTail: string) {
    const tail = stderrTail.trim();
    this.exited = new EngineError(
      "engine_exited",
      `The engine stopped${code === null ? "" : ` (exit code ${code})`}.${tail ? ` Last output:\n${tail}` : ""}`,
    );
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(this.exited);
    }
    this.pending.clear();
    this.ended();
  }
}

function toolError(name: string, body: unknown): EngineError {
  const e = isObj(body) && isObj(body.error) ? body.error : null;
  if (!e) return new EngineError("protocol", `${name} failed without an error body.`);
  const code = typeof e.code === "string" ? e.code : "protocol";
  // A file a newer engine wrote (contract 0.12.0): the user needs an update, not a "damaged project" scare.
  const message =
    code === "newer_format" ? "This project was saved by a newer Tomada. Update to open it." : typeof e.message === "string" ? e.message : `${name} failed.`;
  const head = typeof e.head_revision === "number" ? e.head_revision : undefined;
  return new EngineError(code, message, head);
}
