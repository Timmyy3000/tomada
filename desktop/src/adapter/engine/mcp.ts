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
      clientInfo: { name: this.options.clientName ?? "tomada-desktop", version: this.options.clientVersion ?? "0" },
    });
    if (!isObj(result) || !isObj(result.serverInfo)) throw new EngineError("protocol", "The engine's initialize reply has no serverInfo.");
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
  async callTool<T = unknown>(name: string, args: Json, timeoutMs?: number): Promise<T> {
    const result = await this.request("tools/call", { name, arguments: args }, timeoutMs);
    if (!isObj(result)) throw new EngineError("protocol", `${name}: the engine sent no result.`);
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
    if (result.isError === true) throw toolError(name, body);
    if (body === undefined) throw new EngineError("protocol", `${name}: the engine's reply has no content.`);
    return body as T;
  }

  close(): void {
    this.transport.close();
  }

  /**
   * The engine answers one call at a time, in order, so calls are queued:
   * each is sent when the previous one has settled. The timeout runs from
   * the moment a call is sent.
   */
  private request(method: string, params: Json, timeoutMs?: number): Promise<unknown> {
    const run = this.queue.then(() => this.send(method, params, timeoutMs));
    this.queue = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }

  private send(method: string, params: Json, timeoutMs?: number): Promise<unknown> {
    if (this.exited) return Promise.reject(this.exited);
    const id = this.nextId++;
    const ms = timeoutMs ?? this.options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new EngineError("timeout", `The engine didn't answer ${method === "tools/call" ? String(params.name) : method} within ${Math.round(ms / 1000)} s.`));
      }, ms);
      this.pending.set(id, { resolve, reject, timer });
      this.write({ jsonrpc: "2.0", id, method, params });
    });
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
