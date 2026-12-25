import type { BridgeCall, BridgeCancel, BridgeResult } from "./bridge";
import type { AgentEvent, AgentProvider, AgentSession, McpEndpoint, ProviderId, ProviderModel } from "./events";

/*
 * The agent host: one session per chat, on the provider the chat uses. The app sends commands and gets back the one
 * event stream, each event marked with its chat. One turn at a time per chat.
 *
 * What a session may reach is fixed when the host starts, never taken from a command: the workspace comes from its
 * --root argument and Tomada's MCP is the host's own. A command picks only the model, effort and session to resume, and
 * says which newer Codex the user said yes to.
 */

/** What a chat may choose for its session. */
export interface OpenOptions {
  model?: string;
  effort?: string;
  resume?: string;
  /** The newer Codex the user said yes to. */
  tried?: string;
}

export type HostCommand =
  | { cmd: "status" }
  | { cmd: "models"; provider: ProviderId }
  | { cmd: "open"; chatId: string; provider: ProviderId; options: OpenOptions }
  | { cmd: "send"; chatId: string; text: string }
  | { cmd: "approve"; chatId: string; approvalId: string; allow: boolean }
  | { cmd: "interrupt"; chatId: string }
  | { cmd: "close"; chatId: string }
  | BridgeResult;

export type HostOutput =
  | AgentEvent
  | { type: "status"; installed: Record<ProviderId, boolean> }
  /** The models a provider offers; null when it couldn't say. */
  | { type: "models"; provider: ProviderId; models: ProviderModel[] | null }
  | { type: "opened"; chatId: string }
  | { type: "error"; chatId: string; message: string }
  /** The chat's session had ended by itself, so the request went nowhere: open another and send it again. */
  | { type: "gone"; chatId: string; message: string }
  | BridgeCall
  | BridgeCancel;

/** How long a provider may take to list its models before it is stopped (ms). */
const MODELS_MS = 20_000;

export class AgentHost {
  private readonly sessions = new Map<string, { session: AgentSession; busy: boolean }>();

  constructor(
    private readonly providers: Record<ProviderId, AgentProvider>,
    private readonly out: (o: HostOutput) => void,
    /** Fixed at start: the workspace every session works in, and Tomada's MCP. */
    private readonly fixed: { cwd: string; mcp: McpEndpoint | null },
    /** Tomada's MCP (bridge.ts): each session's own endpoint, and the app's answers to its calls. */
    private readonly bridge?: { settle(r: BridgeResult): void; endpoint(chatId: string): McpEndpoint; cancelChat(chatId: string, revoke?: boolean): void },
  ) {}

  async handle(c: HostCommand): Promise<void> {
    if (c.cmd === "mcp.result") return this.bridge?.settle(c);
    if (c.cmd === "status") return this.out({ type: "status", installed: { claude: this.providers.claude.installed, codex: this.providers.codex.installed } });
    if (c.cmd === "models") return this.models(c.provider);
    const fail = (message: string) => this.out({ type: "error", chatId: c.chatId, message });
    const open = this.sessions.get(c.chatId);
    switch (c.cmd) {
      case "open": {
        open?.session.close();
        this.sessions.delete(c.chatId);
        // The old session's Tomada calls stop with it, and its token no longer works.
        this.bridge?.cancelChat(c.chatId, true);
        try {
          const provider = c.provider === "claude" || c.provider === "codex" ? this.providers[c.provider] : null;
          if (!provider) return fail("Tomada doesn't know that provider.");
          // Only the chat's choices are read from the command; anything else in it is ignored.
          const text = (v: unknown) => (typeof v === "string" && v ? v : undefined);
          const { model, effort, resume, tried } = { model: text(c.options?.model), effort: text(c.options?.effort), resume: text(c.options?.resume), tried: text(c.options?.tried) };
          const mcp = this.bridge ? this.bridge.endpoint(c.chatId) : this.fixed.mcp;
          const session = await provider.open({ ...this.fixed, mcp, ...(model ? { model } : {}), ...(effort ? { effort } : {}), ...(resume ? { resume } : {}), ...(tried ? { tried } : {}) });
          this.sessions.set(c.chatId, { session, busy: false });
          this.out({ type: "opened", chatId: c.chatId });
        } catch (e) {
          fail(e instanceof Error ? e.message : String(e));
        }
        return;
      }
      case "send": {
        if (!open) return fail("This chat has no agent session.");
        if (open.busy) return fail("The agent is still working on the last request.");
        const dead = open.session.dead;
        if (dead) {
          open.session.close();
          this.sessions.delete(c.chatId);
          return this.out({ type: "gone", chatId: c.chatId, message: dead });
        }
        open.busy = true;
        try {
          await open.session.send(c.text, (e) => this.out({ ...e, chatId: c.chatId }));
        } finally {
          open.busy = false;
        }
        return;
      }
      case "approve":
        open?.session.approve(c.approvalId, c.allow);
        return;
      case "interrupt":
        // A Tomada call in flight or queued stops too: an edit queued behind a slow call must not land after Stop.
        this.bridge?.cancelChat(c.chatId);
        await open?.session.interrupt();
        return;
      case "close":
        open?.session.close();
        this.sessions.delete(c.chatId);
        this.bridge?.cancelChat(c.chatId, true);
        return;
    }
  }

  /** Never left unanswered: a provider that fails, says nothing or takes too long has no list. */
  private async models(id: ProviderId): Promise<void> {
    const provider = id === "claude" || id === "codex" ? this.providers[id] : null;
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), MODELS_MS);
    const models = provider?.installed ? await provider.models(this.fixed.cwd, ctrl.signal).catch(() => null) : null;
    clearTimeout(timer);
    this.out({ type: "models", provider: id, models: models?.length ? models : null });
  }

  closeAll(): void {
    for (const [chatId, { session }] of this.sessions) {
      session.close();
      this.bridge?.cancelChat(chatId, true);
    }
    this.sessions.clear();
  }
}
