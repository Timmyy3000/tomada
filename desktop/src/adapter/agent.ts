import type { ProviderEvent, ProviderId } from "../../agent-host/events";
import type { BridgeCall } from "../../agent-host/bridge";
import type { HostCommand, HostOutput } from "../../agent-host/host";
import type { AgentConnection, AgentModel, ChatMessage } from "../domain/types";
import type { AgentSendResult } from "./client";
import type { LineTransport } from "./engine/transport";

/*
 * The app's side of the agent host (agent-host/, the tomada-agent sidecar): one process for all chats, started on
 * first use with the open project's folder as its workspace, and started again when that folder changes. Each chat has
 * its own session in it, opened again when the chat's model or effort changes; the provider's session id carries the
 * conversation over when the provider stays the same. The agent's Tomada tool calls come back from the host as
 * mcp.call and run on `tools`, the app's engine for them; the answer goes back as mcp.result.
 */

export type { ProviderEvent };

/** The models each installed provider offers. "codex:default" runs the model the user's Codex is set to. */
const CATALOG: Record<ProviderId, AgentModel[]> = {
  claude: [
    { id: "claude:opus", label: "Claude Opus", provider: "Claude", efforts: ["Low", "Medium", "High"], defaultEffort: "High" },
    { id: "claude:sonnet", label: "Claude Sonnet", provider: "Claude", efforts: ["Low", "Medium", "High"], defaultEffort: "Medium" },
  ],
  codex: [{ id: "codex:default", label: "Codex", provider: "Codex", efforts: ["Low", "Medium", "High"], defaultEffort: "Medium" }],
};

/** "claude:opus" → provider claude, model opus; "codex:default" has no model of its own. */
function parseModel(id: string): { provider: ProviderId; model?: string } | null {
  const [provider, model] = id.split(":");
  if (provider !== "claude" && provider !== "codex") return null;
  return model && model !== "default" ? { provider, model } : { provider };
}

/**
 * What the agent is sent: the user's words, what they pointed at (as Tomada ids and frames), and the open project as
 * the tomada tools name it.
 */
export function promptOf(message: ChatMessage, project: string): string {
  const refs = message.references.map((r) => `- ${JSON.stringify(r.target)}`).join("\n");
  const pointed = refs ? `\n\nThe user pointed at these (Tomada ids, times in frames):\n${refs}` : "";
  return `${message.text}${pointed}\n\n(Open project: ${JSON.stringify(project)}, the \`project\` argument of the tomada tools.)`;
}

const STOPPED = "The agent stopped unexpectedly. Send the request again to restart it.";

export class AgentLink {
  private transport: Promise<LineTransport> | null = null;
  /** The folder the running host works in: the open project file's folder. */
  private folder: string | null = null;
  /** Chats whose Stop came before their turn reached the host: the request isn't sent. Cleared by the next send. */
  private readonly stopped = new Set<string>();
  /** Who hears each chat's output: the open or the turn waiting on it. */
  private readonly listeners = new Map<string, (o: HostOutput) => void>();
  private statusWaiters: ((installed: Record<ProviderId, boolean>) => void)[] = [];
  /** The session each chat has open, as provider|model|effort, and the provider session to resume. */
  private readonly opened = new Map<string, string>();
  private readonly sessions = new Map<string, { provider: ProviderId; id: string }>();

  constructor(
    /** Starts the host for a project file; it works in that file's folder for its life. */
    private readonly spawn: (project: string) => Promise<LineTransport>,
    /** Runs a Tomada tool call the agent made: the engine's MCP result, unchanged. */
    private readonly tools: (method: BridgeCall["method"], params: unknown) => Promise<unknown> = () => Promise.reject(new Error("Tomada's engine isn't available to the agent.")),
  ) {}

  /** Which providers are installed, as models the composer can offer. `project` is the open project's file. */
  async connection(project: string): Promise<AgentConnection> {
    let installed: Record<ProviderId, boolean>;
    try {
      const t = await this.start(project);
      installed = await new Promise((resolve) => {
        this.statusWaiters.push(resolve);
        this.write(t, { cmd: "status" });
      });
    } catch {
      return { status: "disconnected", models: [] };
    }
    const models = [...(installed.claude ? CATALOG.claude : []), ...(installed.codex ? CATALOG.codex : [])];
    return { status: models.length ? "connected" : "disconnected", models };
  }

  /** One turn: opens the chat's session if needed, then streams the turn's events. Resolves when it has ended. */
  /** `project` is the open project's file; `name` is that project as the engine names it. */
  async send(chatId: string, project: string, name: string, message: ChatMessage, model: { id: string; effort?: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    this.stopped.delete(chatId);
    const parsed = parseModel(model.id);
    if (!parsed) return { delivered: false, reason: "Not sent. Choose a model first." };
    let t: LineTransport;
    try {
      t = await this.start(project);
    } catch (e) {
      return { delivered: false, reason: `Not sent. The agent couldn't start: ${e instanceof Error ? e.message : String(e)}` };
    }
    const effort = model.effort?.toLowerCase();
    const key = `${parsed.provider}|${parsed.model ?? ""}|${effort ?? ""}`;
    if (this.opened.get(chatId) !== key) {
      const earlier = this.sessions.get(chatId);
      const options = { ...(parsed.model ? { model: parsed.model } : {}), ...(effort ? { effort } : {}), ...(earlier?.provider === parsed.provider ? { resume: earlier.id } : {}) };
      const opened = await this.next(chatId, () => this.write(t, { cmd: "open", chatId, provider: parsed.provider, options }), (o) => o.type === "opened" || o.type === "error");
      if (opened.type === "error") return { delivered: false, reason: `Not sent. ${opened.message}` };
      this.opened.set(chatId, key);
    }
    // Stopped while the host started or the session opened: the request never goes out.
    if (this.stopped.delete(chatId)) {
      onEvent({ type: "turn.done", turnId: "", status: "interrupted" });
      return { delivered: true };
    }
    let started = false;
    const end = await this.next(
      chatId,
      () => this.write(t, { cmd: "send", chatId, text: promptOf(message, name) }),
      (o) => {
        if (o.type === "error" || o.type === "opened" || o.type === "status" || o.type === "mcp.call") return o.type === "error";
        const { chatId: _, ...event } = o;
        if (event.type === "session") this.sessions.set(chatId, { provider: parsed.provider, id: event.sessionId });
        if (event.type === "turn.started") started = true;
        onEvent(event);
        return event.type === "turn.done";
      },
    );
    if (end.type === "error" && !started) return { delivered: false, reason: `Not sent. ${end.message}` };
    if (end.type === "error") onEvent({ type: "turn.done", turnId: "", status: "failed", error: end.message });
    return { delivered: true };
  }

  approve(chatId: string, approvalId: string, allow: boolean): void {
    void this.transport?.then((t) => this.write(t, { cmd: "approve", chatId, approvalId, allow }));
  }

  /** Stops the chat's turn: the host's if it has it, and a request still on its way is held back. */
  interrupt(chatId: string): void {
    this.stopped.add(chatId);
    void this.transport?.then((t) => this.write(t, { cmd: "interrupt", chatId }));
  }

  close(): void {
    void this.transport?.then((t) => t.close());
    this.transport = null;
  }

  private start(project: string): Promise<LineTransport> {
    const folder = project.replace(/[\\/][^\\/]*$/, "");
    // Projects in one folder share the host and their chats' sessions.
    if (this.transport && this.folder === folder) return this.transport;
    // Another folder: that host and its sessions go, and a new one starts there.
    if (this.transport) {
      this.close();
      this.opened.clear();
      this.sessions.clear();
    }
    this.folder = folder;
    const started = this.spawn(project).then((t) => {
      t.onLine((line) => this.receive(line));
      t.onExit(() => this.exited(started));
      return t;
    });
    // A failed start is tried again on the next request.
    started.catch(() => {
      if (this.transport === started) this.transport = null;
    });
    this.transport = started;
    return started;
  }

  private write(t: LineTransport, c: HostCommand): void {
    t.send(JSON.stringify(c));
  }

  /** Writes, then hands each of the chat's outputs to `take` until it returns true; resolves with that output. */
  private next(chatId: string, write: () => void, take: (o: HostOutput) => boolean): Promise<HostOutput> {
    return new Promise((resolve) => {
      this.listeners.set(chatId, (o) => {
        if (!take(o)) return;
        this.listeners.delete(chatId);
        resolve(o);
      });
      write();
    });
  }

  private receive(line: string): void {
    let o: HostOutput;
    try {
      o = JSON.parse(line) as HostOutput;
    } catch {
      return;
    }
    if (o.type === "status") {
      for (const w of this.statusWaiters.splice(0)) w(o.installed);
      return;
    }
    if (o.type === "mcp.call") return void this.runTool(o);
    this.listeners.get(o.chatId)?.(o);
  }

  private async runTool(c: BridgeCall): Promise<void> {
    const t = this.transport;
    let answer: HostCommand;
    try {
      answer = { cmd: "mcp.result", callId: c.callId, result: await this.tools(c.method, c.params) };
    } catch (e) {
      answer = { cmd: "mcp.result", callId: c.callId, error: e instanceof Error ? e.message : String(e) };
    }
    // To the host that asked: one started since then never made the call.
    if (t && t === this.transport) void t.then((tr) => this.write(tr, answer));
  }

  /** The host went away: every waiting open or turn ends, and the next request starts a new one. */
  private exited(which: Promise<LineTransport>): void {
    if (this.transport === which) this.transport = null;
    this.opened.clear();
    for (const w of this.statusWaiters.splice(0)) w({ claude: false, codex: false });
    for (const [chatId, listener] of [...this.listeners]) listener({ type: "error", chatId, message: STOPPED });
  }
}
