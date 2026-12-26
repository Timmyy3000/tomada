import { failure, landedRevision, PROVIDER_WAITS_MS, resultText, TOMADA_SERVER, unlessAborted, type AgentProvider, type AgentSession, type McpEndpoint, type ProviderEvent, type ProviderModel, type SessionOptions } from "./events";
import { RpcPeer, type LineIO } from "./jsonRpc";
import { version as VERSION } from "../package.json";

/*
 * Codex through the installed `codex app-server` (JSON-RPC over stdio), signed in as the user already is. One
 * app-server per session. Read-only sandbox, and no shell: Codex's read-only sandbox still lets a command read any
 * file on the disk without asking, so Tomada sessions turn the shell off along with the user's own MCP servers, apps,
 * plugins and browser. What's left is Tomada's MCP and a patch tool whose writes come to the user as an approval.
 */

/** A started `codex app-server`: its stdio as lines, and a way to stop it. */
export type CodexProcess = LineIO & { kill(): void };

/**
 * Codex features that reach past the workspace. Checked against codex 0.179 app-server and each model its picker
 * listed: with these off, a turn asked to read C:/Windows/win.ini, through sub-agents too, has no way to. unified_exec
 * isn't here because 0.179 keeps it on whatever the config says; with shell_tool off it runs nothing, and a command
 * that starts anyway stops the turn (see CodexSession). 0.178 and 0.180 offer each of the 15 models they know the same
 * tools as 0.179, word for word, and refuse the same when a model calls for more, in the JavaScript tool and in
 * sub-agents too.
 */
export const LOCKED_FEATURES = ["shell_tool", "code_mode_host", "apps", "plugins", "browser_use", "browser_use_external", "in_app_browser", "computer_use", "view_image", "image_generation", "hooks", "goals", "tool_suggest", "web_search_cached"];

/**
 * Codex releases (major.minor) the lock was checked on, against every model the picker listed. An older one is refused.
 * A newer one runs only once the person said yes to it, with all turned off that isn't known (KNOWN_ON), and it is
 * stopped at any step that isn't (KNOWN_STEPS). scripts/check-codex.mjs tries each new one, on GitHub.
 */
export const VERIFIED_CODEX = ["0.178", "0.179", "0.180"];

/** What is on by default in the releases above, beside the lock. In a newer one, whatever else is on is turned off. */
export const KNOWN_ON = new Set(
  (
  "analytics_plan_history api_key_cyber_access_programs api_key_model_discovery auth_elicitation bedrock_setup_wizard browser_annotation_api " +
  "browser_use_full_cdp_access cli_daybreak code_mode_host_output_truncation code_mode_interrupt collaboration_modes command_sessions_world_state " +
  "compaction_image_budget concurrent_reasoning_summaries content_item_kinds daemon_auto_start daemon_updates defer_async_user_messaging defer_goal_tools " +
  "deferred_tool_world_state enable_request_compression external_agent_memory_import fast_mode gateway_setup_wizard gcp_setup_wizard guardian_approval " +
  "guardian_include_additional_context guardian_reuse_parent_compaction hide_model_catalog_in_context in_app_chat in_app_dictation " +
  "in_app_local_automation in_app_updates in_app_voice incremental_exec_tools incremental_tools incremental_tools_legacy incremental_tools_legacy_gcp " +
  "instant_interrupt item_ids mcp_connection_sharing mcp_lazy_stdio_startup mcp_oauth_refresh_coordination mcp_shared_repl_cwd mentions_v2 " +
  "model_catalog_in_context model_catalog_lookup multi_agent omit_skill_descriptions pets pets_creation plugin_sharing prediction_preserve_parent_tools " +
  "realtime_conversation reasoning_effort_override remote_plugin resize_all_images retain_client_tool_outputs secret_auth_storage shell_snapshot " +
  "skill_mcp_dependency_install sleep_tool sqlite statsig_gates steer system_proxy_fallback terminal_resize_reflow tool_call_mcp_elicitation " +
  "tool_search_always_defer_mcp_tools tui_app_server tui_extensions_statusline tui_multi_backend tui_workspace ultrafast_mode " +
  "unbounded_connection_retries unified_exec unified_exec_tty unified_image_budget untrusted_as_tool_output workspace_dependencies worktrees " +
  "write_stdin_approval"
  ).split(" "),
);

/** The steps a turn takes in the releases above with the lock on. One of another kind stops a newer Codex. */
const KNOWN_STEPS = new Set(["userMessage", "agentMessage", "plan", "reasoning", "fileChange", "mcpToolCall", "collabAgentToolCall", "subAgentActivity", "sleep", "contextCompaction"]);

const UNSUPPORTED = "This Codex version isn't supported yet.";

/** Codex's version from its user agent ("codex/0.179.0 (Windows …)"), or null. */
export function codexVersion(userAgent: string): string | null {
  return /\/(\d+\.\d+\.\d+)/.exec(userAgent)?.[1] ?? null;
}

/** major.minor of a version, and whether it came after every release the lock was checked on. */
function releaseOf(version: string): { release: string; newer: boolean } {
  const release = version.split(".").slice(0, 2).join(".");
  const [major, minor] = release.split(".").map(Number) as [number, number];
  return { release, newer: VERIFIED_CODEX.map((v) => v.split(".").map(Number) as [number, number]).every(([a, b]) => major > a || (major === a && minor > b)) };
}

/**
 * A thread's config: the features above off, no web search, every MCP server the user has configured off, and Tomada's
 * MCP on. Codex's web search runs at OpenAI without asking anyone, so a film's words could leave in one. Its feature
 * `web_search_cached` no longer decides that (0.178 and later): `web_search` does. `unknown`: a newer Codex's own
 * features that are on and that nobody checked, off too.
 */
export function sessionConfig(mcp: McpEndpoint | null, userServers: string[], unknown: string[] = []): Record<string, unknown> {
  const config: Record<string, unknown> = { web_search: "disabled" };
  for (const f of [...LOCKED_FEATURES, ...unknown]) config[`features.${f}`] = false;
  for (const name of userServers) if (name !== TOMADA_SERVER) config[`mcp_servers.${name}.enabled`] = false;
  // Tomada's own tools run without asking, as Claude's allowedTools lets them (Codex would otherwise ask for each call).
  const own = { default_tools_approval_mode: "approve", tool_timeout_sec: PROVIDER_WAITS_MS / 1000 };
  if (mcp) config[`mcp_servers.${TOMADA_SERVER}`] = "url" in mcp ? { url: mcp.url, ...(mcp.headers ? { http_headers: mcp.headers } : {}), ...own } : { command: mcp.command, args: mcp.args, ...own };
  return config;
}

/** What Tomada reads of the user's Codex config: their MCP servers' names, their model, and whether its provider takes a key. */
interface UserConfig {
  model?: string | null;
  model_reasoning_effort?: string | null;
  mcp_servers?: Record<string, unknown> | null;
  model_provider?: string | null;
  model_providers?: Record<string, { env_key?: unknown } | null> | null;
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
  /** The request went to Codex. */
  sent: boolean;
  /** Stop was asked for, maybe before Codex gave the turn an id: turn/interrupt goes out once it has one. */
  stop: boolean;
}

type Item = { type: string; id: string; server?: string; tool?: string; arguments?: unknown; command?: string; status?: string; result?: { content: unknown[] } | null; error?: { message: string } | null; exitCode?: number | null };

/** A tool-like item: what started, and whether it ended well. Null for messages, reasoning and the like. */
function toolOf(item: Item): { name: string; server?: string; input?: unknown } | null {
  if (item.type === "mcpToolCall") return { name: item.tool ?? "tool", ...(item.server ? { server: item.server } : {}), input: item.arguments };
  if (item.type === "commandExecution") return { name: "shell", input: item.command };
  if (item.type === "fileChange") return { name: "file change" };
  if (item.type === "dynamicToolCall") return { name: item.tool ?? "tool", input: item.arguments };
  if (item.type === "webSearch") return { name: "web search" };
  return null;
}

class CodexSession implements AgentSession {
  private turn: Turn | null = null;
  /** Approvals waiting for the user, by the id the panel answers. */
  private readonly approvals = new Map<string, (allow: boolean) => void>();
  private nextApproval = 1;
  private sessionSent = false;
  /** Set when Codex did what a Tomada session doesn't allow: the turn is stopped and fails with this. */
  private forbidden: string | null = null;
  /** A newer release nobody said yes to yet: asked before anything is sent. */
  private untried: string | null;

  /** Empty until the thread is there. */
  private threadId = "";
  private keyed = false;
  private starting: Promise<void> | null = null;
  /** A turn Codex began by itself and that was stopped: the next request waits for its end, and hears nothing of it. */
  private stray: { id: string; ended: Promise<void>; end: () => void } | null = null;

  constructor(
    readonly peer: RpcPeer,
    private readonly proc: CodexProcess,
    private readonly options: SessionOptions,
    /** Its release (major.minor) when it is newer than those Tomada was checked with. */
    private readonly newer: string | null,
    /** Starts or resumes the thread, locked: its id, whether Codex runs on a key, and the model that answers. */
    private readonly thread: () => Promise<{ id: string; keyed: boolean; model?: string | undefined }>,
  ) {
    this.untried = newer !== options.tried ? newer : null;
  }

  /** The model of this thread, as Codex names it. */
  private answers: string | undefined;

  /** The thread, at once; for a newer release nobody said yes to only after that yes. */
  async open(): Promise<void> {
    if (!this.untried) await this.begun();
  }

  /** One start at a time: a request stopped meanwhile leaves it to the next. */
  private begun(): Promise<void> {
    return (this.starting ??= this.thread()
      .then(({ id, keyed, model }) => void ([this.threadId, this.keyed, this.answers] = [id, keyed, model]))
      .finally(() => (this.starting = null)));
  }

  send(text: string, emit: (e: ProviderEvent) => void): Promise<void> {
    return new Promise<void>((resolve) => {
      const turn: Turn = { id: null, models: [], emit, done: resolve, sent: false, stop: false };
      this.turn = turn;
      if (this.threadId && !this.stray) return this.begin(turn, text);
      this.first(turn).then(
        () => this.turn === turn && this.begin(turn, text),
        (e: Error) => this.finish(turn, "failed", e.message),
      );
    });
  }

  /** What comes before the request: a newer release's question, then the thread, then the end of a turn of Codex's own. */
  private async first(turn: Turn): Promise<void> {
    const newer = this.untried;
    if (newer) {
      const detail = `It’s newer than what Tomada was checked with. Tomada turns off the new features it finds in it, but it could still read files outside this film, or send them out. Your yes counts for every ${newer}.`;
      if (!(await this.ask("", `Try Codex ${newer}?`, detail, newer))) {
        return this.finish(turn, "failed", `Nothing was sent to Codex ${newer}.`);
      }
      this.untried = null;
    }
    if (!this.threadId) await this.begun();
    await this.stray?.ended;
  }

  private begin(turn: Turn, text: string): void {
    turn.sent = true;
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
  }

  /** Asks the person, in the turn that runs. Nothing is asked once it is stopped or broke the rules: no, at once. */
  private ask(turnId: string, title: string, detail?: string, tries?: string): Promise<boolean> {
    const turn = this.turn;
    if (!turn || turn.stop || this.forbidden) return Promise.resolve(false);
    return new Promise((resolve) => {
      const approvalId = `a${this.nextApproval++}`;
      this.approvals.set(approvalId, resolve);
      turn.emit({ type: "approval.needed", turnId, approvalId, title, ...(detail ? { detail } : {}), ...(tries ? { tries } : {}) });
    });
  }

  /** What a step does that a Tomada session doesn't allow, or null. */
  private breaks(item: Item): string | null {
    // The shell and the web are off for Tomada sessions.
    if (item.type === "commandExecution") return "run a command";
    if (item.type === "webSearch") return "search the web";
    if (!this.newer) return null;
    if (!KNOWN_STEPS.has(item.type)) return `do something new (${item.type})`;
    // Codex's own look at what the servers offer comes as "codex"; a server of the person's by that name is off (checkLocked).
    return item.type === "mcpToolCall" && item.server !== TOMADA_SERVER && item.server !== "codex" ? `use the tools of ${item.server ?? "another program"}` : null;
  }

  /** Stops what does that anyway, in the chat's own thread or in a sub-agent's (this Codex has no others), in a turn of ours or in one it began by itself. */
  private guard(item: Item, threadId: string, turnId: string | undefined): void {
    const does = this.breaks(item);
    if (!does) return;
    if (turnId && (threadId !== this.threadId || turnId !== this.turn?.id)) void this.sendInterrupt(turnId, threadId);
    if (!this.turn && turnId && threadId === this.threadId && this.stray?.id !== turnId) {
      let end = () => {};
      this.stray = { id: turnId, ended: new Promise((r) => (end = r)), end: () => end() };
    }
    if (!this.turn || this.forbidden) return;
    this.forbidden = `Codex tried to ${does}, which Tomada doesn't allow, so the request was stopped.`;
    void this.interrupt();
  }

  approve(approvalId: string, allow: boolean): void {
    const answer = this.approvals.get(approvalId);
    if (!answer) return;
    this.approvals.delete(approvalId);
    answer(allow);
  }

  async interrupt(): Promise<void> {
    const turn = this.turn;
    if (!turn || turn.stop) return;
    turn.stop = true;
    // Nothing went out yet, and nothing will.
    if (!turn.sent) this.finish(turn, "interrupted");
    // Waiting approvals are declined: the turn is going.
    for (const id of [...this.approvals.keys()]) this.approve(id, false);
    if (turn.id) await this.sendInterrupt(turn.id);
  }

  private sendInterrupt(turnId: string, threadId = this.threadId): Promise<void> {
    return this.peer.request("turn/interrupt", { threadId, turnId }).then(
      () => {},
      () => {},
    );
  }

  /** Codex gave the turn its id: say it started, and stop it now if Stop came first. */
  private started(turn: Turn, id: string): void {
    if (turn.id !== null) return;
    turn.id = id;
    turn.emit({ type: "turn.started", turnId: id });
    if (turn.stop) void this.sendInterrupt(id);
  }

  close(): void {
    for (const id of [...this.approvals.keys()]) this.approve(id, false);
    if (this.turn) this.finish(this.turn, "interrupted");
    this.proc.kill();
  }

  dead: string | null = null;

  /** The other side went away. */
  lost(reason: string): void {
    this.dead = reason;
    if (this.turn) this.finish(this.turn, this.turn.stop ? "interrupted" : "failed", this.turn.stop ? undefined : reason);
  }

  private finish(turn: Turn, status: "completed" | "interrupted" | "failed", error?: string, noModel = false): void {
    if (this.turn !== turn) return;
    this.turn = null;
    // However it ended: what Codex did against the rules is the reason, and the next turn starts without it.
    if (this.forbidden) [status, error, noModel] = ["failed", this.forbidden, false];
    this.forbidden = null;
    turn.emit({ type: "turn.done", turnId: turn.id ?? "", status, ...(this.answers && status === "completed" ? { models: [...new Set([this.answers, ...turn.models])] } : {}), ...(error ? failure("codex", error, this.keyed, this.options.model, noModel) : {}) });
    turn.done();
  }

  notification(method: string, params: Record<string, unknown>): void {
    const turn = this.turn;
    if (method === "item/started" || method === "item/completed") this.guard(params.item as Item, String(params.threadId), params.turnId as string | undefined);
    if (params.threadId !== this.threadId) return;
    const of = (params.turnId as string | undefined) ?? (params.turn as { id?: string } | undefined)?.id;
    if (this.stray && of === this.stray.id) {
      if (method === "turn/completed") {
        this.stray.end();
        this.stray = null;
      }
      return;
    }
    if (!turn?.sent) return;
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
        const ok = item.status === "completed" && !item.error && (item.exitCode ?? 0) === 0;
        const error = item.error?.message ?? (ok ? undefined : `The ${tool.name} didn't finish.`);
        turn.emit({ type: "tool.finished", turnId, toolId: item.id, ok, ...(error ? { error } : {}) });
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
  request(method: string, params: Record<string, unknown>): Promise<unknown> {
    const turnId = (params.turnId as string | undefined) ?? this.turn?.id ?? "";
    const ask = (title: string, detail: string | undefined, reply: (allow: boolean) => unknown) => this.ask(turnId, title, detail).then(reply);
    switch (method) {
      // Commands are never allowed in a Tomada session, so the user isn't asked.
      case "item/commandExecution/requestApproval":
        return Promise.resolve({ decision: "decline" });
      case "item/fileChange/requestApproval":
        return ask("Change files", (params.reason as string | undefined) ?? (params.grantRoot as string | undefined), (allow) => ({ decision: allow ? "accept" : "decline" }));
      case "mcpServer/elicitation/request":
        return ask(String(params.message ?? `${String(params.serverName)} asks to continue`), undefined, (allow) => ({ action: allow ? "accept" : "decline", content: allow ? {} : null, _meta: null }));
      // The older approval requests: declined, as this client never turns them on.
      case "execCommandApproval":
      case "applyPatchApproval":
        return Promise.resolve({ decision: { denied: { rejection: "Tomada answers approvals through the v2 requests." } } });
      default:
        return Promise.reject(new Error(`Tomada doesn't handle ${method}.`));
    }
  }
}

/** What Codex says of a thread it started or resumed, as far as Tomada reads it. */
interface ThreadStarted {
  thread: { id: string };
  model?: string;
  sandbox?: { type: string; networkAccess?: unknown };
  approvalPolicy?: unknown;
}

/** Codex's features and whether each is on: a thread's own, or without one as the person's config leaves them. */
async function featuresOf(peer: RpcPeer, threadId?: string): Promise<Map<string, boolean>> {
  const features = new Map<string, boolean>();
  let cursor: string | null = null;
  do {
    const page: { data: { name: string; enabled: boolean }[]; nextCursor: string | null } = await peer.request("experimentalFeature/list", { ...(threadId ? { threadId } : {}), cursor, limit: 200 });
    for (const f of page.data) features.set(f.name, f.enabled);
    cursor = page.nextCursor;
  } while (cursor);
  return features;
}

/** Those that are on and that nobody checked. The lock's own are turned off by name. */
export const unknownOn = (features: Map<string, boolean>): string[] => [...features].filter(([f, on]) => on && !KNOWN_ON.has(f) && !LOCKED_FEATURES.includes(f)).map(([f]) => f);

/**
 * Fail closed: the thread's own feature list must name every locked feature, and show it off. Codex ignores a feature
 * name it doesn't know, so a renamed or misspelled one would otherwise leave its tool on without a word. In a newer
 * Codex nothing may be on that nobody checked (some features can't be turned off), and the thread's sandbox, approvals
 * and servers must be as they were asked for. Web search has nothing to read back: a search stops the turn.
 */
async function checkLocked(peer: RpcPeer, r: ThreadStarted, newer: boolean): Promise<void> {
  const features = await featuresOf(peer, r.thread.id);
  const open = LOCKED_FEATURES.filter((f) => features.get(f) !== false);
  if (newer) {
    open.push(...unknownOn(features));
    if (r.sandbox?.type !== "readOnly" || r.sandbox.networkAccess !== false) open.push("writing and the network");
    if (r.approvalPolicy !== "on-request") open.push("acting without asking");
    for (let cursor: string | null = null; ; ) {
      const page: { data: { name: string; runtimeStatus: string | null }[]; nextCursor: string | null } = await peer.request("mcpServerStatus/list", { threadId: r.thread.id, cursor, limit: 100, detail: "toolsAndAuthOnly" });
      for (const s of page.data) if (s.name !== TOMADA_SERVER && s.runtimeStatus !== "disabled") open.push(`the server ${s.name}`);
      if (!page.nextCursor) break;
      cursor = page.nextCursor;
    }
  }
  if (open.length) throw new Error(`${UNSUPPORTED} Tomada couldn't turn off: ${open.join(", ")}.`);
}

export class CodexProvider implements AgentProvider {
  readonly id = "codex" as const;
  constructor(
    private readonly start: () => CodexProcess,
    private readonly found: () => boolean = () => true,
  ) {}

  get installed(): boolean {
    return this.found();
  }

  /**
   * Says hello to a started app-server, and refuses one from before those Tomada was checked with. A newer one's release,
   * or null. Before the person's yes such a one only says its version, and its config and models for the list: no thread, no request.
   */
  private async greet(peer: RpcPeer): Promise<string | null> {
    const init = await peer.request<{ userAgent: string }>("initialize", { clientInfo: { name: "tomada", title: "Tomada", version: VERSION }, capabilities: { experimentalApi: false, requestAttestation: false } });
    const version = codexVersion(init.userAgent);
    const { release, newer } = version ? releaseOf(version) : { release: "", newer: false };
    if (!newer && !VERIFIED_CODEX.includes(release)) {
      throw new Error(`${UNSUPPORTED} Tomada was checked with Codex ${VERIFIED_CODEX.join(", ")}; this is ${version ?? "an unknown version"}.`);
    }
    peer.notify("initialized");
    return newer ? release : null;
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

  async open(options: SessionOptions): Promise<AgentSession> {
    if (!this.installed) throw new Error("Codex isn't installed (not found on PATH).");
    const proc = this.start();
    let session: CodexSession | null = null;
    const peer = new RpcPeer(proc, {
      notification: (method, params) => session?.notification(method, (params ?? {}) as Record<string, unknown>),
      request: (method, params) => (session ? session.request(method, (params ?? {}) as Record<string, unknown>) : Promise.reject(new Error("No session yet."))),
    });
    proc.onClose((reason) => session?.lost(reason));
    try {
      const newer = await this.greet(peer);
      const thread = async () => {
        // `mcp_servers` merges over the user's config, so each of theirs is turned off by name.
        const read = await peer.request<{ config: UserConfig }>("config/read", { cwd: options.cwd });
        const params = {
          cwd: options.cwd,
          approvalPolicy: "on-request",
          sandbox: "read-only",
          ...(options.model ? { model: options.model } : {}),
          config: sessionConfig(options.mcp, Object.keys(read.config.mcp_servers ?? {}), newer ? unknownOn(await featuresOf(peer)) : []),
        };
        const r = await (options.resume ? peer.request<ThreadStarted>("thread/resume", { threadId: options.resume, ...params }) : peer.request<ThreadStarted>("thread/start", params));
        await checkLocked(peer, r, newer !== null);
        return { id: r.thread.id, keyed: codexKeyed(read.config), model: r.model };
      };
      session = new CodexSession(peer, proc, options, newer, thread);
      await session.open();
      return session;
    } catch (e) {
      proc.kill();
      throw e;
    }
  }
}
