import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, join, relative, resolve } from "node:path";
import type { CanUseTool, McpServerConfig, ModelInfo, Options, PermissionResult, PermissionUpdate, Query, SDKMessage, SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";
import { failure, INTRODUCTION, landedRevision, NO, onceOnly, outputOf, PROVIDER_WAITS_MS, resultText, TOMADA_SERVER, unlessAborted, type AgentProvider, type AgentSession, type Answers, type McpEndpoint, type ProviderEvent, type ProviderModel, type Question, type Reply, type SessionOptions } from "./events";

/*
 * Claude through the Claude Agent SDK, running the user's installed Claude under its existing sign-in. One streaming
 * query per session, so turns share a conversation and a turn can be interrupted. It has all it has in a terminal: its
 * tools, and the user's own settings, MCP servers, skills, plugins and instructions, with Tomada's MCP beside them. What
 * the project's folder brings is used only once the user said so (folder.ts). What it asks before is its own business:
 * Tomada picks one of its modes and shows its questions.
 */

export type QueryFn = (params: { prompt: AsyncIterable<SDKUserMessage>; options: Options }) => Query;

/**
 * The environment Claude runs with: the process's, then the `env` block of the user's Claude settings over it, as the
 * CLI applies it itself. That block is where a gateway or cloud sign-in lives, which Tomada has to know of to say what
 * would put a refusal right, and which the list of models needs. A missing or unreadable file adds nothing.
 */
export function claudeEnv(env: Record<string, string | undefined> = process.env, home = homedir()): Record<string, string | undefined> {
  let block: unknown;
  try {
    block = JSON.parse(readFileSync(join(env.CLAUDE_CONFIG_DIR || join(home, ".claude"), "settings.json"), "utf8")).env;
  } catch {
    block = undefined;
  }
  if (!block || typeof block !== "object" || Array.isArray(block)) return { ...env };
  return { ...env, ...Object.fromEntries(Object.entries(block).filter((e): e is [string, string] => typeof e[1] === "string")) };
}

/** What sets Claude up apart from its own login: a gateway, a key or token, or a cloud's sign-in (those are switches). */
const CLAUDE_KEYS = ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"];
const CLAUDE_CLOUDS = ["CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"];

/** Whether one of those is in use, so `claude` login can't put a refusal right. Only looks at what is set. */
export const claudeKeyed = (env: Record<string, string | undefined>): boolean =>
  CLAUDE_KEYS.some((k) => !!env[k]) || CLAUDE_CLOUDS.some((k) => !/^(0|false|no|off)?$/i.test(env[k] ?? ""));

/**
 * Claude's list as Tomada offers it. Its rows are aliases ("opus") that name the model they stand for now: a choice
 * keeps that exact model, so it never changes under the user. Its "default" row stays the default, whatever that is.
 */
export function claudeModels(list: ModelInfo[]): ProviderModel[] {
  const seen = new Set<string | null>();
  return list.flatMap((m) => {
    const isDefault = m.value === "default";
    const exact = m.resolvedModel ?? m.value;
    // Two names for one model: the second keeps its own, so both can be chosen.
    const model = isDefault ? null : seen.has(exact) ? m.value : exact;
    if (seen.has(model)) return [];
    seen.add(model);
    return [{ model, name: m.displayName, ...(exact !== m.displayName && exact !== "default" ? { detail: exact } : {}), efforts: m.supportsEffort ? [...(m.supportedEffortLevels ?? [])] : [], ...(isDefault ? { isDefault: true as const } : {}) }];
  });
}

function mcpServers(mcp: McpEndpoint | null): Record<string, McpServerConfig> {
  if (!mcp) return {};
  const own = { timeout: PROVIDER_WAITS_MS };
  return { [TOMADA_SERVER]: "url" in mcp ? { type: "http", url: mcp.url, ...(mcp.headers ? { headers: mcp.headers } : {}), ...own } : { type: "stdio", command: mcp.command, args: mcp.args, ...own } };
}

/** "mcp__tomada__edit_apply" → server "tomada", tool "edit_apply"; a built-in tool has no server. */
export function splitToolName(name: string): { server?: string; name: string } {
  const m = /^mcp__(.+?)__(.+)$/.exec(name);
  return m ? { server: m[1]!, name: m[2]! } : { name };
}

/** A rule as Claude Code writes it: "Bash(git status)", with brackets inside it marked. */
const ruleText = (r: { toolName: string; ruleContent?: string }) => (r.ruleContent === undefined ? r.toolName : `${r.toolName}(${r.ruleContent.replace(/[\\()]/g, "\\$&")})`);

/** What a rule lets through, in the chat's words. `command`: what is asked about just now. */
function lets(r: { toolName: string; ruleContent?: string }, command: unknown): string {
  const { server, name } = splitToolName(r.toolName);
  const of = r.ruleContent;
  if (server) return `${name} of ${server}, whatever it is given`;
  if (name === "Bash" || name === "PowerShell") return of === undefined ? "every command" : of === command ? "this command" : /[: ]\*$/.test(of) ? `commands that begin with ${of.slice(0, -2)}` : `the command ${of}`;
  if (name === "WebFetch") return of?.startsWith("domain:") ? `pages on ${of.slice(7)}` : "every page";
  if (name === "WebSearch") return "every web search";
  if (name === "Read" && of) return `reading in ${of.replace(/^\/(?=\/)/, "").replace(/\/\*\*$/, "")}`;
  return ruleText(r);
}

/**
 * What Claude Code suggests so that it needn't ask for this again, as far as "always" means that: more rules and folders,
 * never another mode. They hold for this session; the rules it would have written into the folder's settings go to Tomada,
 * as nothing of one person's should lie in a folder that people pass on.
 */
export function alwaysOf(suggestions: PermissionUpdate[] = [], command?: unknown): { updates: PermissionUpdate[]; rules: string[]; what: string } | null {
  const useless = (r: { ruleContent?: string }) => typeof command === "string" && r.ruleContent === command && onceOnly(command);
  const updates = suggestions.flatMap((s): PermissionUpdate[] => {
    if (s.type === "addDirectories") return [s];
    if (s.type !== "addRules" || s.behavior !== "allow") return [];
    const rules = s.rules.filter((r) => !useless(r));
    return rules.length ? [{ ...s, rules }] : [];
  });
  if (!updates.length) return null;
  const texts = (all: PermissionUpdate[]) => all.flatMap((s) => (s.type === "addRules" ? s.rules.map(ruleText) : []));
  const folders = updates.flatMap((s) => (s.type === "addDirectories" ? s.directories : []));
  return { updates: updates.map((s) => ({ ...s, destination: "session" as const })), rules: texts(updates.filter((s) => s.destination !== "session")), what: [...updates.flatMap((s) => (s.type === "addRules" ? s.rules.map((r) => lets(r, command)) : [])), ...folders.map((f) => `everything in ${f}`)].join(", and ") };
}

/** Whole, however long it is: what is left out here is what nobody was asked about. */
const whole = (v: unknown) => {
  const text = typeof v === "string" ? v : JSON.stringify(v, null, 1);
  return text && text !== "{}" ? text : undefined;
};

/** Claude Code's question in the chat's words: what it is about to do, and with what. */
export function questionOf(tool: string, input: Record<string, unknown>, cwd: string, named?: string): { title: string; says?: { by: "Claude"; words: string }; detail?: string } {
  const { server, name } = splitToolName(tool);
  const say = (title: string, detail: unknown) => ({ title, ...(whole(detail) ? { detail: whole(detail)! } : {}) });
  if (server) return say(`Use ${name} of ${server}`, input);
  const file = input.file_path ?? input.notebook_path ?? input.path;
  const inside = typeof file === "string" && !/^\.\.([\\/]|$)/.test(relative(cwd, resolve(cwd, file))) && !isAbsolute(relative(cwd, resolve(cwd, file)));
  switch (name) {
    case "Bash":
    case "PowerShell":
    case "Monitor":
      return { ...say("Run a command", input.command), ...(typeof input.description === "string" && input.description.trim() ? { says: { by: "Claude" as const, words: input.description.trim() } } : {}) };
    case "WebFetch": {
      const url = String(input.url ?? "");
      return say(URL.canParse(url) ? `Open ${new URL(url).host}` : "Open a page", url);
    }
    case "WebSearch":
      return say("Search the web", input.query);
    case "Write":
    case "Edit":
    case "NotebookEdit":
      return say(inside ? "Change a protected file" : "Write outside this project", file);
    case "Read":
    case "Glob":
    case "Grep":
      return say(inside ? "Read a protected file" : "Read outside this project", file ?? input);
    case "ExitPlanMode":
      return say("Go ahead with this plan", input.plan);
    default:
      return say(named ?? name, input);
  }
}

/** The questions Claude asks with its own tool for that, as the chat shows them. Its answers go by the question's words. */
function questionsOf(input: Record<string, unknown>): Question[] {
  const asked = Array.isArray(input.questions) ? (input.questions as { question: string; header?: string; options?: { label: string; description?: string }[]; multiSelect?: boolean }[]) : [];
  return asked.map((q) => ({ id: q.question, question: q.question, ...(q.header ? { header: q.header } : {}), options: (q.options ?? []).map((o) => ({ label: o.label, ...(o.description ? { description: o.description } : {}) })), ...(q.multiSelect ? { several: true as const } : {}) }));
}

/** User messages for a streaming query, pushed one per turn. */
class Inbox implements AsyncIterable<SDKUserMessage> {
  private queue: SDKUserMessage[] = [];
  private wake: (() => void) | null = null;
  private ended = false;
  push(text: string): void {
    this.queue.push({ type: "user", message: { role: "user", content: text }, parent_tool_use_id: null } as SDKUserMessage);
    this.wake?.();
  }
  end(): void {
    this.ended = true;
    this.wake?.();
  }
  async *[Symbol.asyncIterator](): AsyncIterator<SDKUserMessage> {
    for (;;) {
      const next = this.queue.shift();
      if (next) yield next;
      else if (this.ended) return;
      else await new Promise<void>((r) => (this.wake = r));
    }
  }
}

interface Turn {
  id: string;
  emit: (e: ProviderEvent) => void;
  done: () => void;
  interrupted: boolean;
  /** Claude began it by itself. */
  own?: true;
  /** The interrupt was sent again once Claude was seen working on the turn, in case the first came too early. */
  reinterrupted?: boolean;
}

class ClaudeSession implements AgentSession {
  private readonly inbox = new Inbox();
  private readonly query: Query;
  private turn: Turn | null = null;
  private turns = 0;
  private sessionId: string | null = null;
  private sessionSent = false;
  /** Tool calls in flight, by tool_use id: what started, for the result. */
  private readonly tools = new Map<string, { server?: string; name: string }>();
  private readonly approvals = new Map<string, (reply: Reply) => void>();
  private readonly questions = new Map<string, (answers: Answers) => void>();
  /** Tool calls the user didn't allow: what Claude Code says of those is for Claude. */
  private readonly declined = new Set<string>();
  private nextApproval = 1;
  /** Why the query ended, once it has: every later turn fails with it rather than wait on a query that won't answer. */
  dead: string | null = null;
  private readonly keyed: boolean;
  private readonly model: string | undefined;
  /** The models of this turn's answers, a subagent's too. */
  private readonly answered = new Set<string>();

  constructor(
    run: QueryFn,
    options: SessionOptions,
    executable: string | undefined,
    env: Record<string, string | undefined>,
    private readonly own: (e: ProviderEvent) => void,
  ) {
    this.keyed = claudeKeyed(env);
    this.model = options.model;
    const canUseTool: CanUseTool = (toolName, input, { signal, displayName, suggestions, toolUseID }) =>
      new Promise((resolve) => {
        const turn = this.turn;
        if (!turn || turn.interrupted) return resolve({ behavior: "deny", message: turn ? "The user stopped the request." : "No turn is running." });
        const approvalId = `a${this.nextApproval++}`;
        const questions = toolName === "AskUserQuestion" ? questionsOf(input) : [];
        if (questions.length) {
          const done = (result: PermissionResult) => (this.approvals.delete(approvalId), this.questions.delete(approvalId), resolve(result));
          const left = () => done({ behavior: "deny", message: "The user didn't answer. Go on with what seems best to you, or stop there if you can't." });
          this.approvals.set(approvalId, left);
          this.questions.set(approvalId, (answers) => done({ behavior: "allow", updatedInput: { ...input, answers: Object.fromEntries(Object.entries(answers).map(([q, a]) => [q, a.join(", ")])) } }));
          signal.addEventListener("abort", left, { once: true });
          return turn.emit({ type: "question.needed", turnId: turn.id, approvalId, questions });
        }
        const always = alwaysOf(suggestions, input.command);
        const answer = (reply: Reply) => {
          if (!this.approvals.delete(approvalId)) return;
          if (reply === "no") {
            if (!turn.interrupted) this.declined.add(toolUseID);
            return resolve({ behavior: "deny", message: `The user didn't allow this. ${NO}` });
          }
          const more = reply === "always" ? always : null;
          if (more?.rules.length) turn.emit({ type: "rules.added", turnId: turn.id, rules: more.rules });
          resolve({ behavior: "allow", updatedInput: input, ...(more ? { updatedPermissions: more.updates } : {}) });
        };
        this.approvals.set(approvalId, answer);
        signal.addEventListener("abort", () => answer("no"), { once: true });
        turn.emit({ type: "approval.needed", turnId: turn.id, approvalId, ...questionOf(toolName, input, options.cwd, displayName), ...(always ? { more: { for: always.rules.length ? "always" : "chat", what: always.what } } : {}) });
      });
    const full = options.access === "full";
    this.query = run({
      prompt: this.inbox,
      options: {
        cwd: options.cwd,
        ...(options.model ? { model: options.model } : {}),
        ...(options.effort ? { effort: options.effort as NonNullable<Options["effort"]> } : {}),
        ...(options.resume ? { resume: options.resume } : {}),
        ...(executable ? { pathToClaudeCodeExecutable: executable } : {}),
        env,
        includePartialMessages: true,
        // Its own modes: files in the project's folder are written without asking, and it asks before a command that does
        // something, a new website, another server's tools and whatever is outside the folder. Or it never asks, but for
        // what it wants to know from the user, which comes the same way.
        ...(full ? { permissionMode: "bypassPermissions" as const, allowDangerouslySkipPermissions: true } : { permissionMode: "acceptEdits" as const }),
        canUseTool,
        allowedTools: [`mcp__${TOMADA_SERVER}`],
        // The folder's own (project, local) can start programs before anything is asked.
        settingSources: options.folder ? ["user", "project", "local"] : ["user"],
        mcpServers: mcpServers(options.mcp),
        systemPrompt: { type: "preset", preset: "claude_code", append: INTRODUCTION },
      },
    });
    // Not with the settings it starts with: those stand on its command line, and a rule can hold a key. Without them it only asks again.
    if (options.rules?.length) void this.query.applyFlagSettings({ permissions: { allow: options.rules } }).catch(() => {});
    void this.pump();
  }

  send(text: string, emit: (e: ProviderEvent) => void): Promise<void> {
    return new Promise<void>((resolve) => {
      const turn: Turn = { id: `t${++this.turns}`, emit, done: resolve, interrupted: false };
      this.turn = turn;
      if (this.sessionId && !this.sessionSent) this.sendSession(turn);
      emit({ type: "turn.started", turnId: turn.id });
      if (this.dead) return this.finish(turn, "failed", this.dead);
      this.inbox.push(text);
    });
  }

  approve(approvalId: string, reply: Reply): void {
    this.approvals.get(approvalId)?.(reply);
  }

  answer(approvalId: string, answers: Answers): void {
    this.questions.get(approvalId)?.(answers);
  }

  end(taskId: string): void {
    void this.query.stopTask(taskId).catch(() => {});
  }

  async interrupt(): Promise<void> {
    if (!this.turn) return;
    this.turn.interrupted = true;
    for (const answer of [...this.approvals.values()]) answer("no");
    await this.query.interrupt().catch(() => {});
  }

  close(): void {
    for (const answer of [...this.approvals.values()]) answer("no");
    this.dead = "This chat's agent session is closed.";
    if (this.turn) this.finish(this.turn, "interrupted");
    this.inbox.end();
    this.query.close?.();
  }

  private sendSession(turn: Turn): void {
    this.sessionSent = true;
    turn.emit({ type: "session", sessionId: this.sessionId! });
  }

  private finish(turn: Turn, status: "completed" | "interrupted" | "failed", error?: string): void {
    if (this.turn !== turn) return;
    this.turn = null;
    this.tools.clear();
    const models = [...this.answered];
    this.answered.clear();
    turn.emit({ type: "turn.done", turnId: turn.id, status, ...(models.length ? { models } : {}), ...(error ? failure("claude", error, this.keyed, this.model) : {}) });
    turn.done();
  }

  private async pump(): Promise<void> {
    let reason = "Claude Code stopped.";
    try {
      for await (const m of this.query) this.receive(m);
    } catch (e) {
      reason = e instanceof Error ? e.message : String(e);
    }
    this.dead ??= reason;
    if (this.turn?.interrupted) this.finish(this.turn, "interrupted");
    else if (this.turn) this.finish(this.turn, "failed", this.dead);
  }

  private receive(m: SDKMessage): void {
    if (m.type === "system" && m.subtype === "init") {
      this.sessionId = m.session_id;
      if (this.turn && !this.sessionSent) this.sendSession(this.turn);
      return;
    }
    if (m.type === "system" && m.subtype === "background_tasks_changed") return this.own({ type: "background", tasks: m.tasks.filter((t) => !t.ambient).map((t) => ({ id: t.task_id, what: t.description })) });
    // It says something and nobody asked: what it left running has ended, and it goes on by itself.
    if (!this.turn && ((m.type === "stream_event" && m.parent_tool_use_id === null && m.event.type === "message_start") || (m.type === "assistant" && m.parent_tool_use_id === null))) {
      this.turn = { id: `t${++this.turns}`, emit: this.own, done: () => {}, interrupted: false, own: true };
      this.own({ type: "turn.started", turnId: this.turn.id, own: true });
    }
    const turn = this.turn;
    if (!turn) return;
    // Stop can arrive before Claude has picked the message up, when the interrupt does nothing: send it again.
    if (turn.interrupted && !turn.reinterrupted && m.type !== "result") {
      turn.reinterrupted = true;
      void this.query.interrupt().catch(() => {});
    }
    switch (m.type) {
      case "stream_event": {
        // The main agent's text only: a subagent's stream is its own.
        const ev = m.event;
        if (m.parent_tool_use_id === null && ev.type === "content_block_delta" && ev.delta.type === "text_delta") turn.emit({ type: "text.delta", turnId: turn.id, text: ev.delta.text });
        return;
      }
      case "assistant":
        // What Claude Code says itself, as that someone is signed out, is from "<synthetic>".
        if (m.message.model && !m.message.model.startsWith("<")) this.answered.add(m.message.model);
        for (const block of m.message.content) {
          if (block.type !== "tool_use" && block.type !== "mcp_tool_use") continue;
          const tool = block.type === "mcp_tool_use" ? { server: block.server_name, name: block.name } : splitToolName(block.name);
          this.tools.set(block.id, tool);
          turn.emit({ type: "tool.started", turnId: turn.id, toolId: block.id, ...tool, input: block.input });
        }
        return;
      case "user": {
        const content = m.message.content;
        if (typeof content === "string") return;
        for (const block of content) {
          if (block.type !== "tool_result") continue;
          const tool = this.tools.get(block.tool_use_id);
          this.tools.delete(block.tool_use_id);
          const text = resultText(block.content);
          const ok = !block.is_error;
          const why = this.declined.delete(block.tool_use_id) ? ("declined" as const) : !ok && turn.interrupted ? ("stopped" as const) : undefined;
          turn.emit({ type: "tool.finished", turnId: turn.id, toolId: block.tool_use_id, ok, ...(why ? { why } : ok ? {} : { error: text }), ...(ok && tool?.server !== TOMADA_SERVER ? outputOf(text) : {}) });
          const landed = ok && tool ? landedRevision(tool.server, tool.name, text) : null;
          if (landed && tool) turn.emit({ type: "edit.landed", turnId: turn.id, toolId: block.tool_use_id, tool: tool.name, ...landed });
        }
        return;
      }
      case "result":
        // The end of what it began by itself, which a request came in on: that one still goes on.
        if (m.origin?.kind === "task-notification" && !turn.own) return;
        if (turn.interrupted) this.finish(turn, "interrupted");
        // A success can still be an error, as when Claude is signed out: its result is then the error's text.
        else if (m.subtype === "success" && m.is_error) this.finish(turn, "failed", m.result || "Claude Code couldn't answer.");
        else if (m.subtype === "success") this.finish(turn, "completed");
        else this.finish(turn, "failed", m.errors?.join("\n") || m.subtype);
        return;
    }
  }
}

export class ClaudeProvider implements AgentProvider {
  readonly id = "claude" as const;
  /** One that can't be started (`startable`) is as good as none: the page looks again for another, and leads to the setup. */
  get installed(): boolean {
    const found = this.found();
    return found !== null && !/\.cmd$/i.test(found ?? "");
  }
  constructor(
    private readonly run: QueryFn,
    /** The installed Claude to run. Null when it isn't installed; undefined only in tests, for the SDK's own copy. */
    private readonly executable?: string | null | (() => string | null),
    /** Read at each open, so a sign-in the user changes is picked up by the next chat. */
    private readonly env: () => Record<string, string | undefined> = claudeEnv,
  ) {}

  private found(): string | null | undefined {
    return typeof this.executable === "function" ? this.executable() : this.executable;
  }

  /** The program to start, or why there is none. */
  private startable(): string | undefined {
    const executable = this.found();
    if (executable === null) throw new Error("Claude Code isn't installed (not found on PATH).");
    // A script that leads to no program (shim.ts): a Claude from before it was one, or one put there in a way unknown here.
    if (/\.cmd$/i.test(executable ?? "")) throw new Error("Tomada can't start this Claude Code. Update it, or install it with Anthropic's own installer, then try again.");
    return executable;
  }

  /** Asked of a query that is never sent a message: it starts Claude, which answers from its own settings, and stops. */
  async models(cwd: string, signal: AbortSignal): Promise<ProviderModel[]> {
    const executable = this.startable();
    const idle = new Inbox();
    const query = this.run({
      prompt: idle,
      options: { cwd, ...(executable ? { pathToClaudeCodeExecutable: executable } : {}), env: this.env(), tools: [], settingSources: [], strictMcpConfig: true, mcpServers: {} },
    });
    try {
      return claudeModels(await unlessAborted(query.supportedModels(), signal));
    } finally {
      idle.end();
      query.close?.();
    }
  }

  async open(options: SessionOptions, own: (e: ProviderEvent) => void = () => {}): Promise<AgentSession> {
    // Never the SDK's bundled Claude: Tomada uses the user's own install and sign-in, or none.
    return new ClaudeSession(this.run, options, this.startable(), this.env(), own);
  }
}
