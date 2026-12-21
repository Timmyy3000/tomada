/*
 * JSON-RPC over newline-delimited JSON, as `codex app-server` speaks it on stdio: requests both ways, notifications,
 * and no "jsonrpc" field.
 */

/** A line transport: what a child process's stdio gives once split into lines. */
export interface LineIO {
  write(line: string): void;
  onLine(f: (line: string) => void): void;
  /** The other side went away: every pending request fails. */
  onClose(f: (reason: string) => void): void;
}

export interface RpcHandlers {
  notification(method: string, params: unknown): void;
  /** A request from the other side; its result (or thrown error) is the reply. */
  request(method: string, params: unknown): Promise<unknown>;
}

type Id = number | string;

export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
  ) {
    super(message);
  }
}

export class RpcPeer {
  private next = 1;
  private readonly pending = new Map<Id, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
  private closed: string | null = null;

  constructor(
    private readonly io: LineIO,
    private readonly handlers: RpcHandlers,
  ) {
    io.onLine((line) => this.receive(line));
    io.onClose((reason) => {
      this.closed = reason;
      for (const p of this.pending.values()) p.reject(new RpcError(-32000, reason));
      this.pending.clear();
    });
  }

  request<T>(method: string, params: unknown): Promise<T> {
    if (this.closed !== null) return Promise.reject(new RpcError(-32000, this.closed));
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject });
      this.io.write(JSON.stringify({ id, method, params }));
    });
  }

  notify(method: string, params?: unknown): void {
    if (this.closed === null) this.io.write(JSON.stringify(params === undefined ? { method } : { method, params }));
  }

  private receive(line: string): void {
    if (!line.trim()) return;
    let msg: { id?: Id; method?: string; params?: unknown; result?: unknown; error?: { code?: number; message?: string } };
    try {
      msg = JSON.parse(line);
    } catch {
      return; // not ours: a log line on stdout
    }
    if (msg.method === undefined && msg.id !== undefined) {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      if (msg.error) p.reject(new RpcError(msg.error.code ?? -32000, msg.error.message ?? "Request failed."));
      else p.resolve(msg.result);
      return;
    }
    if (msg.method === undefined) return;
    if (msg.id === undefined) {
      this.handlers.notification(msg.method, msg.params);
      return;
    }
    const id = msg.id;
    this.handlers.request(msg.method, msg.params).then(
      (result) => this.closed === null && this.io.write(JSON.stringify({ id, result: result ?? null })),
      (e: unknown) => this.closed === null && this.io.write(JSON.stringify({ id, error: { code: e instanceof RpcError ? e.code : -32000, message: e instanceof Error ? e.message : String(e) } })),
    );
  }
}
