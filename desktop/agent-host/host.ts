import type { BridgeCall, BridgeCancel, BridgeResult } from "./bridge";
import type { Access, AgentEvent, AgentProvider, AgentSession, Answers, FolderSettings, McpEndpoint, ProviderEvent, ProviderId, ProviderModel, Reply, Sandbox, SessionOptions } from "./events";

/*
 * The agent host: one session per chat, on the provider the chat uses. The app sends commands and gets back the one
 * event stream, each event marked with its chat. One turn at a time per chat.
 *
 * The project's folder is fixed when the host starts, never taken from a command: it comes from its --root argument, and
 * Tomada's MCP is the host's own. A command picks the model, effort and session to resume, and brings what the user chose
 * before: how much the agent does without asking, and what they answered for this folder.
 */

/** What a chat may choose for its session. */
export interface OpenOptions {
  model?: string;
  effort?: string;
  resume?: string;
  access?: Access;
  /** Claude Code's own rules that the user said "always" to in this folder. */
  rules?: string[];
  /** What they answered about the folder's own settings, and for which state of them (folder.ts). */
  folder?: { mark: string; use: boolean };
}

export type HostCommand =
  | { cmd: "status" }
  | { cmd: "models"; provider: ProviderId }
  /** Codex's own sandbox on Windows: whether it is there, or `setUp`. */
  | { cmd: "sandbox"; setUp: boolean }
  | { cmd: "open"; chatId: string; provider: ProviderId; options: OpenOptions }
  | { cmd: "send"; chatId: string; text: string }
  | { cmd: "approve"; chatId: string; approvalId: string; reply: Reply }
  | { cmd: "answer"; chatId: string; approvalId: string; answers: Answers }
  /** Ends one thing the agent left running. */
  | { cmd: "end"; chatId: string; taskId: string }
  | { cmd: "interrupt"; chatId: string }
  | { cmd: "close"; chatId: string }
  | BridgeResult;

export type HostOutput =
  /** `outside`: it belongs to no request. */
  | (AgentEvent & { outside?: true })
  | { type: "status"; installed: Record<ProviderId, boolean> }
  /** The models a provider offers; null when it couldn't say. */
  | { type: "models"; provider: ProviderId; models: ProviderModel[] | null }
  | { type: "sandbox"; state: Sandbox | "failed"; error?: string }
  | { type: "opened"; chatId: string }
  | { type: "error"; chatId: string; message: string }
  /** The chat's session had ended by itself, so the request went nowhere: open another and send it again. */
  | { type: "gone"; chatId: string; message: string }
  | BridgeCall
  | BridgeCancel;

/** How long a provider may take to list its models before it is stopped (ms). */
const MODELS_MS = 20_000;
/** Windows asks the user in between, who may be elsewhere (ms). */
const SANDBOX_MS = 10 * 60_000;

/** The question about a folder's own settings: it is the host's, and never a provider's id. */
const FOLDER = "folder";

/** Asks about the folder's own settings with the first request, and only then opens the provider's session. */
class AskingSession implements AgentSession {
  private session: AgentSession | null = null;
  private answered: ((reply: Reply) => void) | null = null;
  private stopped = false;
  private closed = false;

  constructor(
    private readonly theirs: FolderSettings,
    private readonly open: (folder: boolean) => Promise<AgentSession>,
  ) {}

  get dead(): string | null {
    return this.session?.dead ?? null;
  }

  async send(text: string, emit: (e: ProviderEvent) => void): Promise<void> {
    this.stopped = false;
    if (!this.session) {
      emit({ type: "turn.started", turnId: "" });
      const detail = `${this.theirs.files.join("\n")}\n\n${this.theirs.starts ? "They can start programs on this computer, and tell the chat what to do." : "They tell the chat what to do."} Say yes only if you know who made them.`;
      const reply = await new Promise<Reply>((resolve) => {
        this.answered = resolve;
        emit({ type: "approval.needed", turnId: "", approvalId: FOLDER, title: "Use what this folder brings for the chat", detail, folder: this.theirs.mark });
      });
      this.answered = null;
      if (this.stopped) return emit({ type: "turn.done", turnId: "", status: "interrupted" });
      try {
        this.session = await this.open(reply !== "no");
      } catch (e) {
        return emit({ type: "turn.done", turnId: "", status: "failed", error: e instanceof Error ? e.message : String(e) });
      }
      // Stop, or the chat closed, while it opened.
      if (this.closed) this.session.close();
      if (this.stopped) return emit({ type: "turn.done", turnId: "", status: "interrupted" });
    }
    return this.session.send(text, emit);
  }

  answer(approvalId: string, answers: Answers): void {
    this.session?.answer(approvalId, answers);
  }

  end(taskId: string): void {
    this.session?.end(taskId);
  }

  approve(approvalId: string, reply: Reply): void {
    if (approvalId === FOLDER) this.answered?.(reply);
    else this.session?.approve(approvalId, reply);
  }

  async interrupt(): Promise<void> {
    this.stopped = true;
    this.answered?.("no");
    await this.session?.interrupt();
  }

  close(): void {
    this.closed = this.stopped = true;
    this.answered?.("no");
    this.session?.close();
  }
}

export class AgentHost {
  private readonly sessions = new Map<string, { session: AgentSession; busy: boolean }>();

  constructor(
    private readonly providers: Record<ProviderId, AgentProvider>,
    private readonly out: (o: HostOutput) => void,
    /** Fixed at start: the workspace every session works in, and Tomada's MCP. */
    private readonly fixed: { cwd: string; mcp: McpEndpoint | null },
    /** Tomada's MCP (bridge.ts): each session's own endpoint, and the app's answers to its calls. */
    private readonly bridge?: { settle(r: BridgeResult): void; endpoint(chatId: string): McpEndpoint; cancelChat(chatId: string, revoke?: boolean): void },
    /** What the project's folder brings for the agent, looked at anew for each session. */
    private readonly theirs: () => FolderSettings | null = () => null,
  ) {}

  async handle(c: HostCommand): Promise<void> {
    if (c.cmd === "mcp.result") return this.bridge?.settle(c);
    if (c.cmd === "status") return this.out({ type: "status", installed: { claude: this.providers.claude.installed, codex: this.providers.codex.installed } });
    if (c.cmd === "models") return this.models(c.provider);
    if (c.cmd === "sandbox") return this.sandbox(c.setUp === true);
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
          const { model, effort, resume } = { model: text(c.options?.model), effort: text(c.options?.effort), resume: text(c.options?.resume) };
          const rules = Array.isArray(c.options?.rules) ? c.options.rules.filter((r) => typeof r === "string") : [];
          const mcp = this.bridge ? this.bridge.endpoint(c.chatId) : this.fixed.mcp;
          const options: SessionOptions = { ...this.fixed, mcp, access: c.options?.access === "full" ? "full" : "ask", ...(model ? { model } : {}), ...(effort ? { effort } : {}), ...(resume ? { resume } : {}), ...(rules.length ? { rules } : {}) };
          const [theirs, said] = [this.theirs(), c.options?.folder];
          const asks = theirs !== null && said?.mark !== theirs.mark;
          const entry = { session: null as AgentSession | null, busy: false };
          // One turn at a time, also with those it begins by itself.
          const own = (e: ProviderEvent) => {
            if (entry.session && this.sessions.get(c.chatId) !== entry) return;
            if (e.type === "turn.started") entry.busy = true;
            if (e.type === "turn.done") entry.busy = false;
            this.out({ ...e, chatId: c.chatId, outside: true });
          };
          entry.session = asks ? new AskingSession(theirs, (folder) => provider.open({ ...options, folder }, own)) : await provider.open({ ...options, folder: theirs !== null && said?.use === true }, own);
          this.sessions.set(c.chatId, entry as { session: AgentSession; busy: boolean });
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
        open?.session.approve(c.approvalId, c.reply === "once" || c.reply === "always" ? c.reply : "no");
        return;
      case "answer":
        open?.session.answer(c.approvalId, c.answers);
        return;
      case "end":
        open?.session.end(c.taskId);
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

  private async sandbox(setUp: boolean): Promise<void> {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), setUp ? SANDBOX_MS : MODELS_MS);
    const asked = this.providers.codex.sandbox?.(this.fixed.cwd, setUp, ctrl.signal) ?? Promise.resolve("none" as const);
    this.out(await asked.then((state) => ({ type: "sandbox" as const, state }), (e: Error) => ({ type: "sandbox" as const, state: "failed" as const, error: e.message })));
    clearTimeout(timer);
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
