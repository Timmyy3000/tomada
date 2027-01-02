import type { Answers, ProviderEvent, ProviderId, ProviderModel, Reply, Sandbox } from "../../agent-host/events";
import type { BridgeCall } from "../../agent-host/bridge";
import type { HostCommand, HostOutput } from "../../agent-host/host";
import { modelName } from "../../agent-host/modelName";
import type { AgentConnection, AgentModel, ChatMessage, SceneName } from "../domain/types";
import { MAIN } from "../domain/versions";
import { addRules, answerFolder, rightsIn, useChatRights } from "./chatRights";
import type { AgentSendResult } from "./client";
import type { Progress } from "./engine/mcp";
import type { LineTransport } from "./engine/transport";

/*
 * The app's side of the agent host (agent-host/, the tomada-agent sidecar): one process per project folder, started on
 * first use with that folder as its workspace. Only the open project's folder keeps one, except that a turn still
 * running in another keeps its own until it ends. Each chat has its own session, opened again when its model or effort
 * changes or its host went; the provider's session id carries the conversation over when the provider stays the same.
 * The agent's Tomada tool calls come back from the host as mcp.call and run on `tools`, the app's engine for them; the
 * answer goes back as mcp.result. A call names only its chat's own project, whichever one is open, and stops on the
 * host's mcp.cancel, on Stop and on close.
 */

/** The same project path whatever the separators or a leading "./". */
const sameProject = (a: string, b: string) => {
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/^\.\//, "");
  return norm(a) === norm(b);
};

export type { Answers, ProviderEvent, Reply };

/** The providers as Tomada names them (founder, 2026-12-21). */
export const PROVIDER_LABEL: Record<ProviderId, string> = { claude: "Claude Code", codex: "Codex" };

/** A model's id in the app: the provider, then the exact model, which may hold colons itself. "default" names none. */
const modelId = (provider: ProviderId, model: string | null) => `${provider}:${model ?? "default"}`;

/** What a provider offers before its list has come, or without one: whatever the user's own install is set to. */
export const ownDefault = (provider: ProviderId): AgentModel => ({ id: modelId(provider, null), label: `${PROVIDER_LABEL[provider]} default`, provider: PROVIDER_LABEL[provider], efforts: [], isDefault: true });

function offered(provider: ProviderId, m: ProviderModel): AgentModel {
  const exact = m.detail ?? m.model;
  return {
    id: modelId(provider, m.model),
    label: modelName(m.name, exact),
    provider: PROVIDER_LABEL[provider],
    efforts: m.efforts,
    ...(exact ? { detail: exact } : {}),
    ...(m.defaultEffort ? { defaultEffort: m.defaultEffort } : {}),
    ...(m.isDefault ? { isDefault: true as const } : {}),
    ...(m.ownKey ? { ownKey: true as const } : {}),
  };
}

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
export function promptOf(message: ChatMessage, of: Film | string): string {
  const film = filmOf(of);
  // Never by its number, which changes when scenes change places.
  const within = (key: string, s: SceneName | undefined) => (s ? { [key]: { sequence: s.id, name: s.name } } : {});
  const refs = message.references.map((r) => `- ${JSON.stringify({ ...r.target, ...within("in", r.scene), ...within("shows", r.shows) })}`).join("\n");
  const pointed = refs ? `\n\nThe user pointed at these (Tomada ids, times in frames):\n${refs}` : "";
  const { project, branch, title, others } = film;
  const said = (b: { name: string; title: string }) => `${JSON.stringify(b.title)} (branch ${JSON.stringify(b.name)})`;
  // Nothing of versions where there is only one.
  const which = branch === MAIN && !others.length ? "" : ` The version open in the app is ${said({ name: branch, title })}: calls without \`branch\` or \`revision\` are for it.${others.length ? ` There ${others.length === 1 ? "is" : "are"} also ${others.map(said).join(", ")}.` : ""}`;
  const scene = message.scene ? ` The user is in the scene ${JSON.stringify(message.scene.name)}, a timeline of its own in the film: pass \`sequence\`: ${JSON.stringify(message.scene.id)} to work in it, or leave it out for the whole film.` : "";
  return `${message.text}${pointed}\n\n(Open project: ${JSON.stringify(project)}, the \`project\` argument of the tomada tools.${which}${scene})`;
}

/** A name alone is a film with one version. */
const filmOf = (f: Film | string): Film => (typeof f === "string" ? { project: f, branch: MAIN, title: "", others: [] } : f);

/** The film a request is about: its file as the engine names it, the version that is open, and the others there are. */
export interface Film {
  project: string;
  branch: string;
  title: string;
  others: { name: string; title: string }[];
}

/** Codex's and Claude Code's words for a conversation they don't have: it crashed before it was kept, or was deleted since. */
const NOT_KEPT = /no rollout found|no conversation found/i;

const STOPPED = "The chat stopped unexpectedly. Send the request again to restart it.";

/** Whether Codex's own sandbox is there, or why it couldn't be set up. */
export type SandboxAnswer = { state: Sandbox | "failed"; error?: string };

/** A running host and what waits on it. */
interface HostRun {
  folder: string;
  transport: Promise<LineTransport>;
  statusWaiters: ((installed: Record<ProviderId, boolean>) => void)[];
  modelWaiters: { provider: ProviderId; done: (models: ProviderModel[] | null) => void }[];
  sandboxWaiters: ((s: SandboxAnswer) => void)[];
  /** Tomada calls running or queued, by call id: the ids are the host's own, so two hosts can use the same one. */
  calls: Map<string, { chatId: string; stop: AbortController }>;
  /** Chats with a request on its way or a turn running here. */
  busy: Set<string>;
  /** Chats whose agent left something running here: it goes on with that once it has ended. */
  left: Set<string>;
}

export class AgentLink {
  /** By folder: the open project's, and any other with a turn still running. */
  private readonly hosts = new Map<string, HostRun>();
  /** The folder of the project last asked about: the open one. */
  private folder: string | null = null;
  /** Chats whose Stop came before their turn reached the host: the request isn't sent. Cleared by the next send. */
  private readonly stopped = new Set<string>();
  /** Who hears each chat's output, and from which host: the open or the turn waiting on it. */
  private readonly listeners = new Map<string, { host: HostRun; hear: (o: HostOutput) => void }>();
  /** The session each chat has open, where, and as provider|model|effort and what it may do; and the provider session to resume. */
  private readonly opened = new Map<string, { host: HostRun; key: string }>();
  private readonly sessions = new Map<string, { provider: ProviderId; id: string }>();
  /** Chats whose turn asks about what the project's folder brings: which question that is, and for which state of it. */
  private readonly folders = new Map<string, { approvalId: string; folder: string; mark: string }>();
  /** How often the person signed in anew: a session that was opening then has the old sign-in, and is used once. */
  private readonly signIns = { claude: 0, codex: 0 };
  /** Who each chat asks: the engine keeps it with the steps made for it. */
  private readonly providers = new Map<string, ProviderId>();
  /** The message each chat is at: the engine takes back what was done for it as one (docs/history.md). */
  private readonly requests = new Map<string, string>();
  /** Each chat's own project, as the engine names it: the only one its Tomada calls may name. */
  private readonly projects = new Map<string, string>();
  /** The version each chat's calls are for when they name none: the one open when the person asked, or one it has made since. */
  private readonly branches = new Map<string, string>();
  /** The tools that can be told a version. */
  private branching: Promise<Set<string>> | null = null;

  constructor(
    /** Starts the host for a project file; it works in that file's folder for its life. */
    private readonly spawn: (project: string) => Promise<LineTransport>,
    /** Runs a Tomada tool call the agent made: the engine's MCP result, unchanged. `signal` stops it. */
    private readonly tools: (method: BridgeCall["method"], params: unknown, signal: AbortSignal, provider?: ProviderId, onProgress?: (p: Progress) => void) => Promise<unknown> = () => Promise.reject(new Error("Tomada's engine isn't available to the agent.")),
    /** Hears what a chat's agent does outside a request: a turn it begins by itself, and what it left running. */
    private readonly outside: (chatId: string, e: ProviderEvent) => void = () => {},
  ) {}

  /** Which providers are installed, each with its own default to run; `models` asks for the rest. `project` is the open project's file. */
  async connection(project: string): Promise<AgentConnection> {
    let installed: Record<ProviderId, boolean>;
    try {
      const h = this.start(project);
      const t = await h.transport;
      installed = await new Promise((resolve) => {
        h.statusWaiters.push(resolve);
        this.write(t, { cmd: "status" });
      });
    } catch {
      return { status: "disconnected", models: [] };
    }
    const models = (["claude", "codex"] as const).filter((p) => installed[p]).map(ownDefault);
    return { status: models.length ? "connected" : "disconnected", models, installed };
  }

  /** Lets go of the project's host, for a new one with the PATH of now. Not while it works: false then. */
  renew(project: string): boolean {
    const h = this.hosts.get(project.replace(/[\\/][^\\/]*$/, ""));
    if (h?.busy.size || h?.left.size) return false;
    if (h) this.shut(h);
    return true;
  }

  /** The models a provider offers this user, or null when it couldn't say. */
  async models(project: string, provider: ProviderId): Promise<AgentModel[] | null> {
    try {
      const h = this.start(project);
      const t = await h.transport;
      const list = await new Promise<ProviderModel[] | null>((done) => {
        h.modelWaiters.push({ provider, done });
        this.write(t, { cmd: "models", provider });
      });
      return list && list.map((m) => offered(provider, m));
    } catch {
      return null;
    }
  }

  /** Codex's own sandbox on Windows. Once it is set up, every chat on Codex opens again for its next request: it counts for one started since. */
  async sandbox(project: string, setUp: boolean): Promise<SandboxAnswer> {
    try {
      const h = this.start(project);
      const t = await h.transport;
      const answer = await new Promise<SandboxAnswer>((done) => {
        h.sandboxWaiters.push(done);
        this.write(t, { cmd: "sandbox", setUp });
      });
      if (setUp && answer.state === "ready") this.signedInAnew("codex");
      return answer;
    } catch (e) {
      return { state: "failed", error: e instanceof Error ? e.message : String(e) };
    }
  }

  /**
   * One turn: opens the chat's session if needed, then streams the turn's events. Resolves when it has ended.
   * `project` is the chat's project file; `film` says what the engine calls it, and which version is open.
   */
  async send(chatId: string, project: string, of: Film | string, message: ChatMessage, model: { id: string; effort?: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    const film = filmOf(of);
    this.stopped.delete(chatId);
    this.projects.set(chatId, film.project);
    this.branches.set(chatId, film.branch);
    // Never the same again, not after a restart either.
    this.requests.set(chatId, `${chatId}/${crypto.randomUUID()}`);
    const parsed = parseModel(model.id);
    if (!parsed) return { delivered: false, reason: "Not sent. Choose a model first." };
    this.providers.set(chatId, parsed.provider);
    const h = this.start(project);
    h.busy.add(chatId);
    try {
      return await this.turn(h, chatId, film, message, parsed, model.effort?.toLowerCase(), onEvent);
    } finally {
      h.busy.delete(chatId);
      this.closeIdle();
    }
  }

  private async turn(h: HostRun, chatId: string, film: Film, message: ChatMessage, parsed: { provider: ProviderId; model?: string }, effort: string | undefined, onEvent: (e: ProviderEvent) => void, more = 2): Promise<AgentSendResult> {
    /** Another session for the same request, which reached no model yet. */
    const anew = () => this.turn(h, chatId, film, message, parsed, effort, onEvent, more - 1);
    let t: LineTransport;
    try {
      t = await h.transport;
    } catch (e) {
      return { delivered: false, reason: `Not sent. The chat couldn’t start: ${e instanceof Error ? e.message : String(e)}` };
    }
    const { access, taken } = useChatRights.getState();
    const key = `${parsed.provider}|${parsed.model ?? ""}|${effort ?? ""}|${access}|${taken}`;
    const session = this.opened.get(chatId);
    if (session?.host !== h || session.key !== key) {
      const earlier = this.sessions.get(chatId);
      const signIn = this.signIns[parsed.provider];
      const options = { ...(parsed.model ? { model: parsed.model } : {}), ...(effort ? { effort } : {}), ...(earlier?.provider === parsed.provider ? { resume: earlier.id } : {}), access, ...(parsed.provider === "claude" ? { rules: rightsIn(h.folder).rules } : {}), ...(rightsIn(h.folder).brings ? { folder: rightsIn(h.folder).brings! } : {}) };
      const opened = await this.next(h, chatId, () => this.write(t, { cmd: "open", chatId, provider: parsed.provider, options }), (o) => o.type === "opened" || o.type === "error");
      // What the session before it left running ended with it.
      if (h.left.delete(chatId)) this.outside(chatId, { type: "background", tasks: [] });
      if (opened.type === "error" && options.resume && NOT_KEPT.test(opened.message) && more) {
        this.sessions.delete(chatId);
        return anew();
      }
      if (opened.type === "error") return { delivered: false, reason: `Not sent. ${opened.message}` };
      if (signIn === this.signIns[parsed.provider]) this.opened.set(chatId, { host: h, key });
      else this.opened.delete(chatId);
    }
    // Stopped while the host started or the session opened: the request never goes out.
    if (this.stopped.delete(chatId)) {
      onEvent({ type: "turn.done", turnId: "", status: "interrupted" });
      return { delivered: true };
    }
    let started = false;
    let kept = true;
    // Ids start again with each session: an earlier turn's question is nobody's now.
    this.folders.delete(chatId);
    const before = this.sessions.get(chatId);
    const end = await this.next(
      h,
      chatId,
      () => this.write(t, { cmd: "send", chatId, text: promptOf(message, film) }),
      (o) => {
        if (o.type === "error" || o.type === "gone" || o.type === "opened" || o.type === "status" || o.type === "models" || o.type === "sandbox" || o.type === "mcp.call" || o.type === "mcp.cancel") return o.type === "error" || o.type === "gone";
        const { chatId: _, ...event } = o;
        // Claude says so only when it is asked something; the person hears of it only if there is no way on.
        if (event.type === "turn.done" && event.status === "failed" && before && more && NOT_KEPT.test(event.error ?? "")) return !(kept = false);
        if (event.type === "session") this.sessions.set(chatId, { provider: parsed.provider, id: event.sessionId });
        if (event.type === "turn.started") started = true;
        if (event.type === "approval.needed" && event.folder) this.folders.set(chatId, { approvalId: event.approvalId, folder: h.folder, mark: event.folder });
        if (event.type === "rules.added") addRules(h.folder, event.rules);
        if (event.type === "turn.done" && event.rejected) {
          this.signedInAnew(parsed.provider);
          // A conversation that never got past the refusal has nothing to resume.
          if (before) this.sessions.set(chatId, before);
          else this.sessions.delete(chatId);
        }
        onEvent(event);
        return event.type === "turn.done";
      },
    );
    if (!kept) this.sessions.delete(chatId);
    if (end.type === "gone" || !kept) {
      // Its Claude or Codex crashed, maybe long ago: a new one goes on with the conversation, or begins one.
      this.opened.delete(chatId);
      return end.type === "gone" && !more ? { delivered: false, reason: `Not sent. ${end.message}` } : anew();
    }
    if (end.type === "error" && !started) return { delivered: false, reason: `Not sent. ${end.message}` };
    if (end.type === "error") onEvent({ type: "turn.done", turnId: "", status: "failed", error: end.message });
    return { delivered: true };
  }

  /** A session keeps the sign-in, gateway and key it opened with: every chat on this provider opens again for its next request. */
  signedInAnew(provider: ProviderId): void {
    this.signIns[provider]++;
    for (const [id, o] of this.opened) if (o.key.startsWith(`${provider}|`)) this.opened.delete(id);
  }

  approve(chatId: string, approvalId: string, reply: Reply): void {
    const asked = this.folders.get(chatId);
    if (asked?.approvalId === approvalId) answerFolder(asked.folder, asked.mark, reply !== "no");
    this.tell(chatId, { cmd: "approve", chatId, approvalId, reply });
  }

  answer(chatId: string, approvalId: string, answers: Answers): void {
    this.tell(chatId, { cmd: "answer", chatId, approvalId, answers });
  }

  /** Ends one thing the chat's agent left running. */
  end(chatId: string, taskId: string): void {
    this.tell(chatId, { cmd: "end", chatId, taskId });
  }

  /** Stops the chat's turn, whichever project is open: its host's if it has it, and a request still on its way is held back. */
  interrupt(chatId: string): void {
    this.stopped.add(chatId);
    for (const h of this.hosts.values()) stopCalls(h, chatId);
    this.tell(chatId, { cmd: "interrupt", chatId });
  }

  close(): void {
    for (const h of [...this.hosts.values()]) this.shut(h);
  }

  /** To the host that has the chat's turn or session. */
  private tell(chatId: string, c: HostCommand): void {
    const h = [...this.hosts.values()].find((x) => x.busy.has(chatId)) ?? this.opened.get(chatId)?.host;
    h?.transport.then(
      (t) => this.write(t, c),
      () => {}, // it never started: the turn waiting on it says so
    );
  }

  /** The host of a project's folder, started if it isn't running. Projects in one folder share it. */
  private start(project: string): HostRun {
    const folder = project.replace(/[\\/][^\\/]*$/, "");
    this.folder = folder;
    this.closeIdle();
    const running = this.hosts.get(folder);
    if (running) return running;
    const h: HostRun = { folder, transport: this.spawn(project), statusWaiters: [], modelWaiters: [], sandboxWaiters: [], calls: new Map(), busy: new Set(), left: new Set() };
    this.hosts.set(folder, h);
    h.transport.then(
      (t) => {
        t.onLine((line) => this.receive(h, line));
        t.onExit(() => this.gone(h));
      },
      // A failed start is tried again on the next request.
      () => this.forget(h),
    );
    return h;
  }

  /** Another folder's host goes once none of its chats has a turn, or anything left running: their sessions are resumed when they're next used. */
  private closeIdle(): void {
    for (const h of [...this.hosts.values()]) if (h.folder !== this.folder && !h.busy.size && !h.left.size) this.shut(h);
  }

  private shut(h: HostRun): void {
    this.forget(h);
    h.transport.then(
      (t) => t.close(),
      () => {},
    );
  }

  /** Nothing more is asked of this host, and nobody but its running turns waits on it. */
  private forget(h: HostRun): void {
    if (this.hosts.get(h.folder) === h) this.hosts.delete(h.folder);
    stopCalls(h);
    for (const [chatId, o] of this.opened) {
      if (o.host !== h) continue;
      this.opened.delete(chatId);
      // What it left running ended with it, and so did a turn of its own.
      if (h.busy.has(chatId) && !this.listeners.has(chatId)) this.outside(chatId, { type: "turn.done", turnId: "", status: "interrupted" });
      this.outside(chatId, { type: "background", tasks: [] });
    }
    for (const w of h.statusWaiters.splice(0)) w({ claude: false, codex: false });
    answerModels(h, null);
    for (const w of h.sandboxWaiters.splice(0)) w({ state: "failed", error: "The chat stopped." });
  }

  private write(t: LineTransport, c: HostCommand): void {
    t.send(JSON.stringify(c));
  }

  /** Writes, then hands each of the chat's outputs to `take` until it returns true; resolves with that output. */
  private next(host: HostRun, chatId: string, write: () => void, take: (o: HostOutput) => boolean): Promise<HostOutput> {
    return new Promise((resolve) => {
      this.listeners.set(chatId, {
        host,
        hear: (o) => {
          if (!take(o)) return;
          this.listeners.delete(chatId);
          resolve(o);
        },
      });
      write();
    });
  }

  private receive(h: HostRun, line: string): void {
    let o: HostOutput;
    try {
      o = JSON.parse(line) as HostOutput;
    } catch {
      return;
    }
    if (o.type === "status") {
      for (const w of h.statusWaiters.splice(0)) w(o.installed);
      return;
    }
    if (o.type === "models") return answerModels(h, o.models, o.provider);
    if (o.type === "sandbox") {
      for (const w of h.sandboxWaiters.splice(0)) w({ state: o.state, ...(o.error ? { error: o.error } : {}) });
      return;
    }
    if (o.type === "mcp.call") return void this.runTool(h, o);
    if (o.type === "mcp.cancel") return h.calls.get(o.callId)?.stop.abort();
    if ("outside" in o && o.outside) {
      const { chatId, outside: _, ...event } = o;
      return this.hearOutside(h, chatId, event);
    }
    const l = this.listeners.get(o.chatId);
    if (l?.host === h) l.hear(o);
  }

  private hearOutside(h: HostRun, chatId: string, e: ProviderEvent): void {
    // Its host stays as long as it works, as with a request.
    if (e.type === "turn.started") h.busy.add(chatId);
    if (e.type === "turn.done") h.busy.delete(chatId);
    if (e.type === "rules.added") addRules(h.folder, e.rules);
    if (e.type === "background") h.left[e.tasks.length ? "add" : "delete"](chatId);
    this.outside(chatId, e);
    if (e.type === "turn.done" || e.type === "background") this.closeIdle();
  }

  /** What the app itself says of a chat's turn: to the request that waits, or of a turn the agent began by itself. */
  private sayOf(h: HostRun, chatId: string, e: ProviderEvent): void {
    const l = this.listeners.get(chatId);
    if (l) return l.host === h ? l.hear({ ...e, chatId }) : undefined;
    if (h.busy.has(chatId)) this.outside(chatId, e);
  }

  /** A call with the message it is made for, beside whatever its program sends along. */
  private marked({ chatId, method, params }: BridgeCall): unknown {
    const request = this.requests.get(chatId);
    if (method !== "tools/call" || !request) return params;
    const call = params as { _meta?: object } | null;
    return { ...call, _meta: { ...call?._meta, "tomada/request": request } };
  }

  /**
   * The same call for the version its chat is at, when it names none: the engine would take main, and the agent would
   * change or look at another film than the person sees. Every call of such a chat waits for the same thing first, so
   * none overtakes another; on main nothing waits.
   */
  private forVersion(c: BridgeCall): BridgeCall | Promise<BridgeCall> {
    const branch = this.branches.get(c.chatId);
    return c.method !== "tools/call" || !branch || branch === MAIN ? c : this.withBranch(c, branch);
  }
  private async withBranch(c: BridgeCall, branch: string): Promise<BridgeCall> {
    this.branching ??= this.tools("tools/list", {}, new AbortController().signal).then((r) => {
      const all = (r as { tools?: { name: string; inputSchema?: { properties?: object } }[] }).tools ?? [];
      return new Set(all.filter((t) => t.inputSchema?.properties && "branch" in t.inputSchema.properties).map((t) => t.name));
    });
    this.branching.catch(() => (this.branching = null));
    const can = await this.branching;
    const call = c.params as { name?: unknown; arguments?: Record<string, unknown> } | null;
    // One tool stands for four in the list, of which one reads a version; the four still go by their own names too.
    const name = call?.name === "upkeep" ? call.arguments?.do : call?.name;
    if (!call?.arguments || call.arguments.branch !== undefined || call.arguments.revision !== undefined || !(can.has(String(name)) || name === "render_verify")) return c;
    return { ...c, params: { ...call, arguments: { ...call.arguments, branch } } };
  }

  /** What a chat has just made is what it goes on with, and what the app may open. */
  private madeVersion(h: HostRun, c: BridgeCall, result: unknown): unknown {
    const call = c.params as { name?: unknown } | null;
    const r = result as { isError?: boolean; structuredContent?: { name?: unknown }; content?: { type: string; text?: string }[] } | null;
    if (c.method !== "tools/call" || call?.name !== "branch_create" || !r || r.isError) return result;
    let name = r.structuredContent?.name;
    if (name === undefined) {
      try {
        name = (JSON.parse(r.content?.find((x) => x.type === "text")?.text ?? "") as { name?: unknown }).name;
      } catch {
        return result;
      }
    }
    if (typeof name !== "string") return result;
    this.branches.set(c.chatId, name);
    this.sayOf(h, c.chatId, { type: "version.made", turnId: "", name });
    const note = `Your calls without \`branch\` or \`revision\` are for ${JSON.stringify(name)} from here on.`;
    return { ...r, content: [...(r.content ?? []), { type: "text", text: note }] };
  }

  private async runTool(h: HostRun, asked: BridgeCall): Promise<void> {
    let c = asked;
    let answer: HostCommand;
    const own = this.projects.get(c.chatId);
    const named = c.method === "tools/call" ? (c.params as { arguments?: { project?: unknown } } | null)?.arguments?.project : undefined;
    if (named !== undefined && (own === undefined || typeof named !== "string" || !sameProject(named, own))) {
      // The agent's engine is rooted at the workspace: without this, it could edit or export any project in it.
      const text = `Tomada's tools work only on this chat's project${own ? `, ${JSON.stringify(own)}` : ""}. ${JSON.stringify(named)} isn't it.`;
      answer = { cmd: "mcp.result", callId: c.callId, result: { content: [{ type: "text", text }], isError: true } };
    } else {
      const stop = new AbortController();
      h.calls.set(c.callId, { chatId: c.chatId, stop });
      const name = String((c.params as { name?: unknown } | null)?.name);
      const far = (p: Progress) => {
        // A stopped call can say something yet: by then the chat may be at its next turn.
        if (!stop.signal.aborted) this.sayOf(h, c.chatId, { type: "tool.progress", turnId: "", name, ...p });
      };
      try {
        const meant = this.forVersion(c);
        if (meant instanceof Promise) {
          c = await meant;
          if (stop.signal.aborted) throw new Error("Cancelled.");
        }
        answer = { cmd: "mcp.result", callId: c.callId, result: this.madeVersion(h, c, await this.tools(c.method, this.marked(c), stop.signal, this.providers.get(c.chatId), far)) };
      } catch (e) {
        answer = { cmd: "mcp.result", callId: c.callId, error: e instanceof Error ? e.message : String(e) };
      } finally {
        h.calls.delete(c.callId);
      }
    }
    // To the host that asked: one started since then never made the call.
    if (this.hosts.get(h.folder) === h) void h.transport.then((t) => this.write(t, answer));
  }

  /** The host went away: every open or turn waiting on it ends, and the next request starts a new one. */
  private gone(h: HostRun): void {
    this.forget(h);
    for (const [chatId, l] of [...this.listeners]) if (l.host === h) l.hear({ type: "error", chatId, message: STOPPED });
  }
}

/** Answers whoever waits for a provider's models, or for any. */
function answerModels(h: HostRun, models: ProviderModel[] | null, provider?: ProviderId): void {
  const all = h.modelWaiters;
  h.modelWaiters = all.filter((w) => provider !== undefined && w.provider !== provider);
  for (const w of all) if (!h.modelWaiters.includes(w)) w.done(models);
}

/** Stops the chat's Tomada calls, or every one: a queued call is never sent, a running one is cancelled. */
function stopCalls(h: HostRun, chatId?: string): void {
  for (const c of h.calls.values()) if (chatId === undefined || c.chatId === chatId) c.stop.abort();
}
