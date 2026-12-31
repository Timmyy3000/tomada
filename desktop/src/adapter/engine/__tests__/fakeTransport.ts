import { ENGINE_CONTRACT } from "../engineClient";
import type { LineTransport } from "../transport";

type Msg = { jsonrpc: "2.0"; id?: number; method: string; params?: Record<string, unknown> };

/** In-memory transport: records what the client sends and lets a test answer. */
export class FakeTransport implements LineTransport {
  sent: Msg[] = [];
  closed = false;
  private lineCb: (line: string) => void = () => {};
  private exitCb: (code: number | null, tail: string) => void = () => {};
  /** Answer each request as it arrives; return undefined to stay silent. */
  responder: ((msg: Msg) => unknown) | null = null;

  send(line: string) {
    const msg = JSON.parse(line) as Msg;
    this.sent.push(msg);
    if (msg.id !== undefined && this.responder) {
      // Since 0.28 a project_status without detail "full" is a summary ("start" says more, and is asked for by name), with no state, media or branches: a fake that
      // answered it in full would hide a read that forgot to ask.
      const args = msg.params?.arguments as { detail?: string } | undefined;
      if (msg.method === "tools/call" && msg.params?.name === "project_status" && args?.detail !== "full" && args?.detail !== "start") {
        queueMicrotask(() => this.emit(toolResult(msg.id!, { error: { code: "invalid_request", message: "project_status without detail \"full\" is a summary (0.28)" } }, true)));
        return;
      }
      const out = this.responder(msg) ?? (msg.params?.name === "history_list" ? toolResult(msg.id, { revisions: [] }) : undefined);
      if (out !== undefined) queueMicrotask(() => this.emit(out));
    }
  }
  onLine(cb: (line: string) => void) {
    this.lineCb = cb;
  }
  onExit(cb: (code: number | null, tail: string) => void) {
    this.exitCb = cb;
  }
  close() {
    this.closed = true;
  }
  emit(msg: unknown) {
    this.lineCb(typeof msg === "string" ? msg : JSON.stringify(msg));
  }
  exit(code: number | null, tail = "") {
    this.exitCb(code, tail);
  }
}

export const toolResult = (id: number, body: unknown, isError = false) => ({
  jsonrpc: "2.0",
  id,
  result: { content: [{ type: "text", text: JSON.stringify(body) }], structuredContent: body, isError },
});

export const initResult = (id: number, contract = ENGINE_CONTRACT) => ({
  jsonrpc: "2.0",
  id,
  result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "tomada", version: "0.0.1", contract } },
});
