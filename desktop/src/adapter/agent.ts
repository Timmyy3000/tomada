import type { ProviderEvent, ProviderId, ProviderModel } from "../../agent-host/events";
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
 * mcp.call and run on `tools`, the app's engine for them; the answer goes back as mcp.result. A call names only the
 * chat's open project, and stops on the host's mcp.cancel, on Stop and on close.
 */

/** The same project path whatever the separators or a leading "./". */
const sameProject = (a: string, b: string) => {
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/^\.\//, "");
  return norm(a) === norm(b);
};

export type { ProviderEvent };

/** The providers as Tomada names them (founder, 2026-12-21). */
export const PROVIDER_LABEL: Record<ProviderId, string> = { claude: "Claude Code", codex: "Codex" };

/** A model's id in the app: the provider, then the exact model, which may hold colons itself. "default" names none. */
const modelId = (provider: ProviderId, model: string | null) => `${provider}:${model ?? "default"}`;

/** What a provider offers before its list has come, or without one: whatever the user's own install is set to. */
const ownDefault = (provider: ProviderId): AgentModel => ({ id: modelId(provider, null), label: `${PROVIDER_LABEL[provider]} default`, provider: PROVIDER_LABEL[provider], efforts: [], isDefault: true });

const offered = (provider: ProviderId, m: ProviderModel): AgentModel => ({
  id: modelId(provider, m.model),
  label: m.name,
  provider: PROVIDER_LABEL[provider],
  efforts: m.efforts,
  ...(m.detail ? { detail: m.detail } : {}),
  ...(m.defaultEffort ? { defaultEffort: m.defaultEffort } : {}),
  ...(m.isDefault ? { isDefault: true as const } : {}),
});

/** "claude:claude-opus-5-6" → provider claude and that model; "codex:default" has no model of its own. */
function parseModel(id: string): { provider: ProviderId; model?: string } | null {
  const at = id.indexOf(":");
  const [provider, model] = [id.slice(0, at), id.slice(at + 1)];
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
  private modelWaiters: { provider: ProviderId; done: (models: ProviderModel[] | null) => void }[] = [];
  /** The session each chat has open, as provider|model|effort, and the provider session to resume. */
  private readonly opened = new Map<string, string>();
  private readonly sessions = new Map<string, { provider: ProviderId; id: string }>();
  /** Each chat's open project, as the engine names it: the only one its Tomada calls may name. */
  private readonly projects = new Map<string, string>();
  /** Tomada calls running or queued, by call id. */
  private readonly calls = new Map<string, { chatId: string; stop: AbortController }>();

  constructor(
    /** Starts the host for a project file; it works in that file's folder for its life. */
    private readonly spawn: (project: string) => Promise<LineTransport>,
    /** Runs a Tomada tool call the agent made: the engine's MCP result, unchanged. `signal` stops it. */
    private readonly tools: (method: BridgeCall["method"], params: unknown, signal: AbortSignal) => Promise<unknown> = () => Promise.reject(new Error("Tomada's engine isn't available to the agent.")),
  ) {}

  /** Which providers are installed, each with its own default to run; `models` asks for the rest. `project` is the open project's file. */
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
    const models = (["claude", "codex"] as const).filter((p) => installed[p]).map(ownDefault);
    return { status: models.length ? "connected" : "disconnected", models, installed };
  }

  /** The models a provider offers this user, or null when it couldn't say. */
  async models(project: string, provider: ProviderId): Promise<AgentModel[] | null> {
    try {
      const t = await this.start(project);
      const list = await new Promise<ProviderModel[] | null>((done) => {
        this.modelWaiters.push({ provider, done });
        this.write(t, { cmd: "models", provider });
      });
      return list && list.map((m) => offered(provider, m));
    } catch {
      return null;
    }
  }

  /** One turn: opens the chat's session if needed, then streams the turn's events. Resolves when it has ended. */
  /** `project` is the open project's file; `name` is that project as the engine names it. */
  async send(chatId: string, project: string, name: string, message: ChatMessage, model: { id: string; effort?: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    this.stopped.delete(chatId);
    this.projects.set(chatId, name);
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
    const before = this.sessions.get(chatId);
    const end = await this.next(
      chatId,
      () => this.write(t, { cmd: "send", chatId, text: promptOf(message, name) }),
      (o) => {
        if (o.type === "error" || o.type === "opened" || o.type === "status" || o.type === "models" || o.type === "mcp.call" || o.type === "mcp.cancel") return o.type === "error";
        const { chatId: _, ...event } = o;
        if (event.type === "session") this.sessions.set(chatId, { provider: parsed.provider, id: event.sessionId });
        if (event.type === "turn.started") started = true;
        if (event.type === "turn.done" && event.rejected) {
          // A session keeps the sign-in, gateway and key it opened with: every chat on this provider opens again for its next request.
          for (const [id, k] of this.opened) if (k.startsWith(`${parsed.provider}|`)) this.opened.delete(id);
          // A conversation that never got past the refusal has nothing to resume.
          if (before) this.sessions.set(chatId, before);
          else this.sessions.delete(chatId);
        }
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
    this.stopCalls(chatId);
    void this.transport?.then((t) => this.write(t, { cmd: "interrupt", chatId }));
  }

  close(): void {
    this.stopCalls();
    this.answerModels(null);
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
    if (o.type === "models") return this.answerModels(o.models, o.provider);
    if (o.type === "mcp.call") return void this.runTool(o);
    if (o.type === "mcp.cancel") return this.calls.get(o.callId)?.stop.abort();
    this.listeners.get(o.chatId)?.(o);
  }

  /** Answers whoever waits for a provider's models, or for any. */
  private answerModels(models: ProviderModel[] | null, provider?: ProviderId): void {
    const all = this.modelWaiters;
    this.modelWaiters = all.filter((w) => provider !== undefined && w.provider !== provider);
    for (const w of all) if (!this.modelWaiters.includes(w)) w.done(models);
  }

  /** Stops the chat's Tomada calls, or every one: a queued call is never sent, a running one is cancelled. */
  private stopCalls(chatId?: string): void {
    for (const c of this.calls.values()) if (chatId === undefined || c.chatId === chatId) c.stop.abort();
  }

  private async runTool(c: BridgeCall): Promise<void> {
    const t = this.transport;
    let answer: HostCommand;
    const open = this.projects.get(c.chatId);
    const named = c.method === "tools/call" ? (c.params as { arguments?: { project?: unknown } } | null)?.arguments?.project : undefined;
    if (named !== undefined && (open === undefined || typeof named !== "string" || !sameProject(named, open))) {
      // The agent's engine is rooted at the workspace: without this, it could edit or export any project in it.
      const text = `Tomada's tools work only on the open project${open ? `, ${JSON.stringify(open)}` : ""}. ${JSON.stringify(named)} isn't it.`;
      answer = { cmd: "mcp.result", callId: c.callId, result: { content: [{ type: "text", text }], isError: true } };
    } else {
      const stop = new AbortController();
      this.calls.set(c.callId, { chatId: c.chatId, stop });
      try {
        answer = { cmd: "mcp.result", callId: c.callId, result: await this.tools(c.method, c.params, stop.signal) };
      } catch (e) {
        answer = { cmd: "mcp.result", callId: c.callId, error: e instanceof Error ? e.message : String(e) };
      } finally {
        this.calls.delete(c.callId);
      }
    }
    // To the host that asked: one started since then never made the call.
    if (t && t === this.transport) void t.then((tr) => this.write(tr, answer));
  }

  /** The host went away: every waiting open or turn ends, and the next request starts a new one. */
  private exited(which: Promise<LineTransport>): void {
    if (this.transport === which) this.transport = null;
    this.stopCalls();
    this.opened.clear();
    for (const w of this.statusWaiters.splice(0)) w({ claude: false, codex: false });
    this.answerModels(null);
    for (const [chatId, listener] of [...this.listeners]) listener({ type: "error", chatId, message: STOPPED });
  }
}
