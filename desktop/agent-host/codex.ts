import { failure, INTRODUCTION, landedRevision, onceOnly, outputOf, PROVIDER_WAITS_MS, resultText, TOMADA_SERVER, unlessAborted, type Access, type AgentProvider, type AgentSession, type Answers, type McpEndpoint, type ProviderEvent, type ProviderModel, type Reply, type Sandbox, type SessionOptions } from "./events";
import { RpcPeer, type LineIO } from "./jsonRpc";
import { version as VERSION } from "../package.json";

/*
 * Codex through the installed `codex app-server` (JSON-RPC over stdio), signed in as the user already is. One
 * app-server per session. It has all it has in a terminal: commands, files, the web, and the user's own MCP servers,
 * plugins, skills and instructions, with Tomada's MCP beside them. What the project's folder brings is used only once the
 * user said so (folder.ts). Tomada picks one of its ways of asking and shows its questions. Any version is run: one that
 * can't start a chat says so itself.
 */

/** Claude Code goes on by itself once something it left running has ended. Codex doesn't (0.180), and would promise it all the same. */
const NOT_WOKEN = "Nothing wakes you when a command you left running ends. So don't promise to say when it is done: wait for it, or tell the user that it goes on and that they can ask you about it.";

/** A started `codex app-server`: its stdio as lines, and a way to stop it with all it started. */
export type CodexProcess = LineIO & { kill(): void };

/** What Tomada reads of the user's Codex config: their model and instructions, how its commands are shut in on Windows, and whether its provider takes a key. */
interface UserConfig {
  model?: string | null;
  model_reasoning_effort?: string | null;
  developer_instructions?: string | null;
  windows?: { sandbox?: string | null } | null;
  model_provider?: string | null;
  model_providers?: Record<string, { env_key?: unknown } | null> | null;
}

/**
 * How Codex asks. "full" never does. Otherwise a command runs shut in, where it can write in the project's folder and not
 * go online, and Codex asks for one that needs more. That holds where Codex's sandbox does: on Linux, on macOS, and on
 * Windows once it is set up as "elevated". Where it isn't set up on Windows, Codex asks before every command by itself.
 * The "unelevated" one only points programs at a proxy that leads nowhere, and one that takes no notice is online
 * (tried with 0.180): there Codex is told to ask before each.
 */
export function asking(access: Access, config: UserConfig, windows = process.platform === "win32"): { approvalPolicy: string; sandbox: string } {
  if (access === "full") return { approvalPolicy: "never", sandbox: "danger-full-access" };
  return { approvalPolicy: windows && config.windows?.sandbox === "unelevated" ? "untrusted" : "on-request", sandbox: "workspace-write" };
}

/**
 * A thread's config beside the user's own: Tomada's MCP, and whether the project's folder is trusted. Codex would write
 * that down by itself, and start what the folder brings, as soon as it may write there. It takes no notice of the setting
 * by its dotted name (`projects."…".trust_level`), only of the whole table.
 */
export function sessionConfig(mcp: McpEndpoint | null, cwd: string, folder: boolean): Record<string, unknown> {
  const config: Record<string, unknown> = { projects: { [cwd]: { trust_level: folder ? "trusted" : "untrusted" } } };
  // Tomada's own tools run without asking, as Claude's allowedTools lets them (Codex would otherwise ask for each call).
  const own = { enabled: true, default_tools_approval_mode: "approve", tool_timeout_sec: PROVIDER_WAITS_MS / 1000 };
  if (mcp) config[`mcp_servers.${TOMADA_SERVER}`] = "url" in mcp ? { url: mcp.url, ...(mcp.headers ? { http_headers: mcp.headers } : {}), ...own } : { command: mcp.command, args: mcp.args, ...own };
  return config;
}

/** Whether Codex's provider reads a key from the environment (`env_key`) rather than its login. Never which one. */
export const codexKeyed = (c: UserConfig): boolean => !!(c.model_provider && c.model_providers?.[c.model_provider]?.env_key);

/** Whether it runs on something of the person's own (a gateway, a local model), where its login says nothing. */
export const codexOwn = (c: UserConfig): boolean => !!c.model_provider && c.model_provider !== "openai";

/** A row of Codex's `model/list` (0.179), as far as Tomada reads it. */
interface CodexModel {
  model: string;
  displayName: string;
  hidden: boolean;
  isDefault: boolean;
  supportedReasoningEfforts: { reasoningEffort: string }[];
  defaultReasoningEffort: string;
}

/**
 * Codex's list as Tomada offers it, without the models Codex hides. The default is the model the user's config names,
 * at the effort it names; the list's own default only stands in for a config that names none.
 */
export function codexModels(list: CodexModel[], config: UserConfig): ProviderModel[] {
  const shown = list.filter((m) => !m.hidden);
  const own = config.model ?? shown.find((m) => m.isDefault)?.model;
  const models = shown.map((m): ProviderModel => {
    const efforts = m.supportedReasoningEfforts.map((e) => e.reasoningEffort);
    const isDefault = m.model === own;
    const set = isDefault ? config.model_reasoning_effort : null;
    const effort = set && efforts.includes(set) ? set : m.defaultReasoningEffort;
    return { model: m.model, name: m.displayName, efforts, ...(efforts.includes(effort) ? { defaultEffort: effort } : {}), ...(isDefault ? { isDefault: true as const } : {}) };
  });
  // A configured model the list doesn't have (a gateway's own) is still what Codex runs by default.
  return models.some((m) => m.isDefault) ? models : [{ model: null, name: "Codex default", ...(own ? { detail: own } : {}), efforts: [], isDefault: true }, ...models];
}

interface Turn {
  id: string | null;
  /** Those Codex gave it to besides the thread's own. */
  models: string[];
  emit: (e: ProviderEvent) => void;
  done: () => void;
  /** Stop was asked for, maybe before Codex gave the turn an id: turn/interrupt goes out once it has one. */
  stop: boolean;
  /** Codex began it by itself. */
  own?: true;
}

type Item = {
  type: string;
  id: string;
  server?: string;
  tool?: string;
  arguments?: unknown;
  command?: string;
  query?: string;
  action?: { type: string; url?: string | null; queries?: string[] | null } | null;
  aggregatedOutput?: string | null;
  path?: string;
  prompt?: string | null;
  changes?: { path: string }[];
  status?: string;
  result?: { content: unknown[] } | null;
  error?: { message: string } | null;
  exitCode?: number | null;
};

/**
 * The shells Codex starts commands with, by their whole path in the system's own places (each backslash can come doubled).
 * Its model can name another, and the chat may write in the project's folder: a program called "bash" there has to be seen.
 */
const SHELLS = [
  /^\/(?:usr\/)?bin\/(?:bash|zsh|sh) -l?c /,
  /^"C:\\{1,2}Program Files\\{1,2}PowerShell\\{1,2}\d+(?:-preview)?\\{1,2}pwsh\.exe" (?:-NoProfile )?-Command /,
  /^"?C:\\{1,2}Windows\\{1,2}System32\\{1,2}WindowsPowerShell\\{1,2}v1\.0\\{1,2}powershell\.exe"? (?:-NoProfile )?-Command /i,
];

/**
 * A command without the shell that Codex starts it with, as its model wrote it. Only where the shell takes it word for
 * word: with a quote or a backslash-quote inside it stays whole, so that what is asked about is never another command.
 */
export function bare(command: string): string {
  const shell = SHELLS.map((s) => s.exec(command)?.[0]).find(Boolean);
  const inside = shell && /^(?:'([^']+)'|"([^"$`\\]+)"|([^\s'"]+))$/s.exec(command.slice(shell.length));
  return inside ? (inside[1] ?? inside[2] ?? inside[3])! : command;
}

/** A tool-like item: what started, and whether it ended well. Null for messages, reasoning and the like. */
function toolOf(item: Item): { name: string; server?: string; input?: unknown } | null {
  switch (item.type) {
    case "mcpToolCall":
      return { name: item.tool ?? "tool", ...(item.server ? { server: item.server } : {}), input: item.arguments };
    case "commandExecution":
      return { name: "shell", input: bare(item.command ?? "") };
    case "fileChange":
      return { name: "file change", input: item.changes?.map((c) => c.path) };
    case "dynamicToolCall":
      return { name: item.tool ?? "tool", input: item.arguments };
    case "webSearch":
      // What it was shows only at the end: a search, or a page it opened.
      return item.action?.url ? { name: "web page", input: item.action.url } : { name: "web search", input: item.query || item.action?.queries?.join(", ") };
    case "imageView":
      return { name: "image view", input: item.path };
    case "imageGeneration":
      return { name: "image generation" };
    case "collabAgentToolCall":
      return item.tool === "spawnAgent" ? { name: "helper", input: item.prompt } : null;
    default:
      return null;
  }
}

/** What Codex asks before it runs a command (item/commandExecution/requestApproval), as far as Tomada reads it. */
interface CommandQuestion {
  kind?: string;
  command?: string | null;
  reason?: string | null;
  networkApprovalContext?: { host: string } | null;
  proposedExecpolicyAmendment?: string[] | null;
  proposedNetworkPolicyAmendments?: { host: string; action: string }[] | null;
}
/** What it asks for a server, a tool of one among them (mcpServer/elicitation/request). */
interface ServerQuestion {
  serverName?: string;
  message?: string;
  _meta?: { codex_approval_kind?: string; persist?: string | string[]; tool_title?: string; tool_name?: string; tool_params?: unknown } | null;
}

interface Question {
  title: string;
  /** Codex's reason, in its own words. */
  says?: string | undefined;
  detail?: string | undefined;
  more?: { for: "always" | "chat"; what: string } | undefined;
}

class CodexSession implements AgentSession {
  private turn: Turn | null = null;
  /** Approvals waiting for the user, by the id the panel answers. */
  private readonly approvals = new Map<string, (reply: Reply) => void>();
  private nextApproval = 1;
  private sessionSent = false;
  /** Turns that run in threads of its sub-agents, and every thread that ran a command: Stop ends those too. */
  private readonly others = new Map<string, string>();
  private readonly ran = new Set<string>();
  private readonly questions = new Map<string, (answers: Answers | null) => void>();
  /** The thread each command that still runs is in. */
  private readonly left = new Map<string, string>();

  constructor(
    private readonly peer: RpcPeer,
    private readonly proc: CodexProcess,
    private readonly options: SessionOptions,
    /** The thread, whether Codex runs on a key, and the model that answers, as Codex names it. */
    private readonly threadId: string,
    private readonly keyed: boolean,
    private readonly answers: string | undefined,
    private readonly own: (e: ProviderEvent) => void,
  ) {}

  send(text: string, emit: (e: ProviderEvent) => void): Promise<void> {
    return new Promise<void>((resolve) => {
      const turn: Turn = { id: null, models: [], emit, done: resolve, stop: false };
      this.turn = turn;
      if (!this.sessionSent) {
        this.sessionSent = true;
        turn.emit({ type: "session", sessionId: this.threadId });
      }
      const params = {
        threadId: this.threadId,
        input: [{ type: "text", text, text_elements: [] }],
        ...(this.options.effort ? { effort: this.options.effort } : {}),
      };
      this.peer.request<{ turn: { id: string } }>("turn/start", params).then(
        (r) => this.started(turn, r.turn.id),
        (e: Error) => this.finish(turn, "failed", e.message),
      );
    });
  }

  /** Asks the person, in the turn that runs. Nothing is asked once it is stopped: no, at once. */
  private ask(turnId: string, { title, says, detail, more }: Question): Promise<Reply> {
    const turn = this.turn;
    if (!turn || turn.stop) return Promise.resolve("no");
    return new Promise((resolve) => {
      const approvalId = `a${this.nextApproval++}`;
      this.approvals.set(approvalId, resolve);
      turn.emit({ type: "approval.needed", turnId, approvalId, title, ...(says ? { says: { by: "Codex", words: says } } : {}), ...(detail ? { detail } : {}), ...(more ? { more } : {}) });
    });
  }

  approve(approvalId: string, reply: Reply): void {
    const answer = this.approvals.get(approvalId);
    if (!answer) return this.questions.has(approvalId) && reply === "no" ? this.answer(approvalId, null) : undefined;
    this.approvals.delete(approvalId);
    answer(reply);
  }

  answer(approvalId: string, answers: Answers | null): void {
    const answered = this.questions.get(approvalId);
    this.questions.delete(approvalId);
    answered?.(answers);
  }

  private declineAll(): void {
    for (const id of [...this.approvals.keys()]) this.approve(id, "no");
    for (const id of [...this.questions.keys()]) this.answer(id, null);
  }

  end(taskId: string): void {
    const threadId = this.left.get(taskId);
    if (threadId) void this.peer.request("thread/backgroundTerminals/terminate", { threadId, processId: taskId }).then(() => this.look(), () => {});
  }

  /** What it left running: asked after each turn, and when a command ends outside one. */
  private async look(): Promise<void> {
    if (!this.ran.size) return;
    const tasks: { id: string; what: string }[] = [];
    this.left.clear();
    for (const threadId of this.ran) {
      const r = await this.peer.request<{ data: { processId: string; command: string }[] }>("thread/backgroundTerminals/list", { threadId }).catch(() => ({ data: [] }));
      for (const t of r.data) {
        this.left.set(t.processId, threadId);
        tasks.push({ id: t.processId, what: t.command });
      }
    }
    this.own({ type: "background", tasks });
  }

  async interrupt(): Promise<void> {
    const turn = this.turn;
    if (!turn || turn.stop) return;
    turn.stop = true;
    // Waiting approvals are declined: the turn is going.
    this.declineAll();
    if (turn.id) await this.stopAll(turn.id);
  }

  private sendInterrupt(turnId: string, threadId = this.threadId): Promise<void> {
    return this.peer.request("turn/interrupt", { threadId, turnId }).then(
      () => {},
      () => {},
    );
  }

  /**
   * Codex ends the turn on Stop and lets its commands run on, with what they started (0.180). They are ended here: by its
   * own request for that, or with the whole program, which the next request starts again.
   */
  private async stopAll(turnId: string): Promise<void> {
    await Promise.all([this.sendInterrupt(turnId), ...[...this.others].map(([thread, turn]) => this.sendInterrupt(turn, thread))]);
    if (!this.ran.size) return;
    await Promise.all([...this.ran].map((threadId) => this.peer.request("thread/backgroundTerminals/clean", { threadId }))).then(
      () => void this.look(),
      () => this.proc.kill(),
    );
  }

  /** Codex gave the turn its id: say it started, and stop it now if Stop came first. */
  private started(turn: Turn, id: string): void {
    if (turn.id !== null) return;
    turn.id = id;
    turn.emit({ type: "turn.started", turnId: id, ...(turn.own ? { own: true as const } : {}) });
    if (turn.stop) void this.stopAll(id);
  }

  close(): void {
    this.declineAll();
    if (this.turn) this.finish(this.turn, "interrupted");
    this.proc.kill();
  }

  dead: string | null = null;

  /** The other side went away. */
  lost(reason: string): void {
    this.dead = reason;
    if (this.left.size) this.own({ type: "background", tasks: [] });
    if (this.turn) this.finish(this.turn, this.turn.stop ? "interrupted" : "failed", this.turn.stop ? undefined : reason);
  }

  private finish(turn: Turn, status: "completed" | "interrupted" | "failed", error?: string, noModel = false): void {
    if (this.turn !== turn) return;
    this.declineAll();
    this.turn = null;
    turn.emit({ type: "turn.done", turnId: turn.id ?? "", status, ...(this.answers && status === "completed" ? { models: [...new Set([this.answers, ...turn.models])] } : {}), ...(error ? failure("codex", error, this.keyed, this.options.model, noModel) : {}) });
    turn.done();
    void this.look();
  }

  notification(method: string, params: Record<string, unknown>): void {
    const threadId = String(params.threadId);
    const of = (params.turnId as string | undefined) ?? (params.turn as { id?: string } | undefined)?.id;
    if (method === "item/started" && (params.item as Item).type === "commandExecution") this.ran.add(threadId);
    if (threadId !== this.threadId) {
      if (method === "turn/started" && of) this.others.set(threadId, of);
      if (method === "turn/completed") this.others.delete(threadId);
      return;
    }
    if (!this.turn && method === "turn/started") this.turn = { id: null, models: [], emit: this.own, done: () => {}, stop: false, own: true };
    const turn = this.turn;
    if (!turn) return void (method === "item/completed" && (params.item as Item).type === "commandExecution" && this.look());
    const turnId = of ?? turn.id ?? "";
    if (turnId) this.started(turn, turnId);
    switch (method) {
      case "model/rerouted":
        // It gave this turn to another of its models.
        if (typeof params.toModel === "string") turn.models.push(params.toModel);
        return;
      case "item/agentMessage/delta":
        turn.emit({ type: "text.delta", turnId, text: String(params.delta ?? "") });
        return;
      case "item/started": {
        const item = params.item as Item;
        const tool = toolOf(item);
        if (tool) turn.emit({ type: "tool.started", turnId, toolId: item.id, ...tool });
        return;
      }
      case "item/completed": {
        const item = params.item as Item;
        const tool = toolOf(item);
        if (!tool) return;
        // Some, as a search, have no status: they are done.
        const ok = (item.status ?? "completed") === "completed" && !item.error && (item.exitCode ?? 0) === 0;
        const said = item.type === "commandExecution" ? (item.aggregatedOutput ?? "") : item.type === "mcpToolCall" && item.server !== TOMADA_SERVER ? resultText(item.result?.content) : "";
        const why = ok ? undefined : item.status === "declined" ? ("declined" as const) : turn.stop ? ("stopped" as const) : undefined;
        const error = why ? undefined : (item.error?.message ?? (ok ? undefined : `The ${tool.name} didn't finish.`));
        turn.emit({ type: "tool.finished", turnId, toolId: item.id, ok, ...(why ? { why } : {}), ...(error ? { error } : {}), ...outputOf(said), ...(item.type === "webSearch" && tool.input ? { input: tool.input } : {}) });
        const landed = ok ? landedRevision(item.server, item.tool ?? "", resultText(item.result?.content)) : null;
        if (landed) turn.emit({ type: "edit.landed", turnId, toolId: item.id, tool: item.tool ?? "", ...landed });
        return;
      }
      case "turn/completed": {
        const t = params.turn as { status: string; error: { message: string; codexErrorInfo?: unknown } | null };
        const status = t.status === "completed" ? "completed" : t.status === "interrupted" ? "interrupted" : "failed";
        this.finish(turn, status, t.error?.message, t.error?.codexErrorInfo === "modelNotFound");
        return;
      }
    }
  }

  /** Codex asks before something: the panel shows it, and the reply goes back in Codex's shape. */
  async request(method: string, params: Record<string, unknown>): Promise<unknown> {
    const turnId = (params.turnId as string | undefined) ?? this.turn?.id ?? "";
    const ask = (q: Question) => this.ask(turnId, q);
    const reason = (params.reason as string | null | undefined) ?? undefined;
    switch (method) {
      case "item/commandExecution/requestApproval": {
        const q = params as CommandQuestion;
        const host = q.networkApprovalContext?.host;
        const open = host ? q.proposedNetworkPolicyAmendments?.find((a) => a.action === "allow" && a.host === host) : undefined;
        // Its own rule for the terminal, kept in the user's Codex settings: commands that begin like this.
        const begins = host ? undefined : q.proposedExecpolicyAmendment;
        const command = bare(q.command ?? "");
        // Its rule is a beginning, also where that is all of the command: "git push" lets "git push --force" through. Only
        // the shell with its whole script is for this one alone, as nothing that follows a script changes it.
        const exact = !begins?.length || (begins.length > 1 && begins.at(-1) === command);
        const whole = exact || begins.join(" ") === command;
        const reply = await ask({
          title: host ? `Open ${host}` : q.kind === "writeStdin" ? "Type into a running command" : "Run a command",
          says: reason,
          detail: command || undefined,
          more: !host && whole && onceOnly(command) ? undefined : open ? { for: "always", what: `pages on ${open.host}` } : begins?.length ? { for: "always", what: exact ? "this command" : `commands that begin with ${begins.join(" ")}` } : { for: "chat", what: host ? `pages on ${host}` : "this command" },
        });
        if (reply !== "always") return { decision: reply === "once" ? "accept" : "decline" };
        if (open) return { decision: { applyNetworkPolicyAmendment: { network_policy_amendment: open } } };
        return { decision: begins?.length ? { acceptWithExecpolicyAmendment: { execpolicy_amendment: begins } } : "acceptForSession" };
      }
      case "item/fileChange/requestApproval": {
        const root = params.grantRoot as string | null | undefined;
        const reply = await ask({ title: "Write outside this project", says: reason, detail: root ?? undefined, more: { for: "chat", what: root ? `everything in ${root}` : "these files" } });
        return { decision: reply === "no" ? "decline" : reply === "always" ? "acceptForSession" : "accept" };
      }
      case "item/permissions/requestApproval": {
        const reply = await ask({ title: "Go beyond this project", says: reason, detail: JSON.stringify(params.permissions, null, 1), more: { for: "chat", what: "the same" } });
        return reply === "no" ? { permissions: {}, scope: "turn" } : { permissions: params.permissions, scope: reply === "always" ? "session" : "turn" };
      }
      case "mcpServer/elicitation/request": {
        const q = params as ServerQuestion;
        const server = String(q.serverName ?? "a server");
        const keeps = [q._meta?.persist ?? []].flat();
        const tool = q._meta?.codex_approval_kind === "mcp_tool_call";
        const reply = await ask({
          title: tool ? `Use ${q._meta?.tool_name ?? q._meta?.tool_title ?? "a tool"} of ${server}` : `${server} asks to continue`,
          detail: [q.message, tool && q._meta?.tool_params ? JSON.stringify(q._meta.tool_params, null, 1) : ""].filter(Boolean).join("\n\n") || undefined,
          more: tool && keeps.length ? { for: keeps.includes("always") ? "always" : "chat", what: `${q._meta?.tool_name ?? "this tool"} of ${server}` } : undefined,
        });
        const persist = reply === "always" && keeps.length ? (keeps.includes("always") ? "always" : "session") : null;
        return { action: reply === "no" ? "decline" : "accept", content: reply === "no" ? null : {}, _meta: persist ? { persist } : null };
      }
      case "item/tool/requestUserInput": {
        const turn = this.turn;
        if (!turn || turn.stop) return { answers: {} };
        const asked = params.questions as { id: string; header?: string; question: string; isSecret?: boolean; options?: { label: string; description?: string }[] | null }[];
        const answers = await new Promise<Answers | null>((resolve) => {
          const approvalId = `a${this.nextApproval++}`;
          this.questions.set(approvalId, resolve);
          turn.emit({ type: "question.needed", turnId, approvalId, questions: asked.map((q) => ({ id: q.id, question: q.question, ...(q.header ? { header: q.header } : {}), options: q.options ?? [], ...(q.isSecret ? { secret: true as const } : {}) })) });
        });
        return { answers: Object.fromEntries(Object.entries(answers ?? {}).map(([id, a]) => [id, { answers: a }])) };
      }
      default:
        throw new Error(`Tomada doesn't handle ${method}.`);
    }
  }
}

/** What Codex says of a thread it started or resumed, as far as Tomada reads it. */
interface ThreadStarted {
  thread: { id: string };
  model?: string;
}

export class CodexProvider implements AgentProvider {
  readonly id = "codex" as const;
  constructor(
    private readonly start: () => CodexProcess,
    private readonly found: () => boolean = () => true,
    private readonly windows = process.platform === "win32",
  ) {}

  get installed(): boolean {
    return this.found();
  }

  /** Says hello to a started app-server. `experimentalApi`: ending the commands it left running is still behind that. */
  private async greet(peer: RpcPeer): Promise<void> {
    await peer.request("initialize", { clientInfo: { name: "tomada", title: "Tomada", version: VERSION }, capabilities: { experimentalApi: true, requestAttestation: false } });
    peer.notify("initialized");
  }

  /**
   * Codex sets its Windows sandbox up itself: two accounts in which its commands run, firewall rules that keep them
   * offline, and `sandbox = "elevated"` in the user's Codex settings. Only that one holds (`asking`). It counts for a
   * Codex started afterwards.
   */
  async sandbox(cwd: string, setUp: boolean, signal: AbortSignal): Promise<Sandbox> {
    if (!this.windows || !this.installed) return "none";
    const proc = this.start();
    let done: (r: { success: boolean; error?: string | null }) => void = () => {};
    const completed = new Promise<{ success: boolean; error?: string | null }>((resolve) => (done = resolve));
    proc.onClose((reason) => done({ success: false, error: reason }));
    const peer = new RpcPeer(proc, { notification: (method, params) => method === "windowsSandbox/setupCompleted" && done(params as { success: boolean }), request: () => Promise.reject(new Error("Nothing runs here.")) });
    const ask = async (): Promise<Sandbox> => {
      await this.greet(peer);
      const { config } = await peer.request<{ config: UserConfig }>("config/read", { cwd });
      if (config.windows?.sandbox === "elevated") return "ready";
      if (!setUp) return "needed";
      await peer.request("windowsSandbox/setupStart", { mode: "elevated", cwd });
      const { success, error } = await completed;
      if (!success) throw new Error(error || "Codex didn't say why.");
      return "ready";
    };
    try {
      return await unlessAborted(ask(), signal);
    } finally {
      proc.kill();
    }
  }

  async models(cwd: string, signal: AbortSignal): Promise<ProviderModel[]> {
    if (!this.installed) throw new Error("Codex isn't installed (not found on PATH).");
    const proc = this.start();
    try {
      return await unlessAborted(this.list(new RpcPeer(proc, { notification: () => {}, request: () => Promise.reject(new Error("Nothing runs here.")) }), cwd), signal);
    } finally {
      proc.kill();
    }
  }

  private async list(peer: RpcPeer, cwd: string): Promise<ProviderModel[]> {
    await this.greet(peer);
    const { config } = await peer.request<{ config: UserConfig }>("config/read", { cwd });
    const all: CodexModel[] = [];
    const pages = new Set<string | null>();
    // Until there is no next page, or one comes round again.
    for (let cursor: string | null = null; !pages.has(cursor); ) {
      pages.add(cursor);
      const page: { data: CodexModel[]; nextCursor: string | null } = await peer.request("model/list", { cursor, includeHidden: false });
      all.push(...page.data);
      if (!page.nextCursor) break;
      cursor = page.nextCursor;
    }
    const models = codexModels(all, config);
    return codexOwn(config) ? models.map((m) => ({ ...m, ownKey: true })) : models;
  }

  async open(options: SessionOptions, own: (e: ProviderEvent) => void = () => {}): Promise<AgentSession> {
    if (!this.installed) throw new Error("Codex isn't installed (not found on PATH).");
    const proc = this.start();
    let session: CodexSession | null = null;
    const peer = new RpcPeer(proc, {
      notification: (method, params) => session?.notification(method, (params ?? {}) as Record<string, unknown>),
      request: (method, params) => (session ? session.request(method, (params ?? {}) as Record<string, unknown>) : Promise.reject(new Error("No session yet."))),
    });
    proc.onClose((reason) => session?.lost(reason));
    try {
      await this.greet(peer);
      const { config } = await peer.request<{ config: UserConfig }>("config/read", { cwd: options.cwd });
      const params = {
        cwd: options.cwd,
        ...asking(options.access ?? "ask", config),
        ...(options.model ? { model: options.model } : {}),
        // The user's own come first: this takes their place otherwise.
        developerInstructions: [config.developer_instructions, `${INTRODUCTION} ${NOT_WOKEN}`].filter(Boolean).join("\n\n"),
        config: sessionConfig(options.mcp, options.cwd, options.folder === true),
      };
      const r = await (options.resume ? peer.request<ThreadStarted>("thread/resume", { threadId: options.resume, ...params }) : peer.request<ThreadStarted>("thread/start", params));
      return (session = new CodexSession(peer, proc, options, r.thread.id, codexKeyed(config), r.model, own));
    } catch (e) {
      proc.kill();
      throw e;
    }
  }
}
