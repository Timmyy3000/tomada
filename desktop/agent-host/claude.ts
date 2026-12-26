import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { CanUseTool, McpServerConfig, ModelInfo, Options, Query, SDKMessage, SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";
import { failure, landedRevision, PROVIDER_WAITS_MS, resultText, TOMADA_SERVER, unlessAborted, type AgentProvider, type AgentSession, type McpEndpoint, type ProviderEvent, type ProviderModel, type SessionOptions } from "./events";

/*
 * Claude through the Claude Agent SDK, running the user's installed Claude under its existing sign-in. One streaming
 * query per session, so turns share a conversation and a turn can be interrupted. Built-in tools are only Read, Glob
 * and Grep; edits go through Tomada's MCP; the user's own settings, hooks and MCP servers stay out.
 */

export type QueryFn = (params: { prompt: AsyncIterable<SDKUserMessage>; options: Options }) => Query;

/** Built-in tools the agent has: reading the workspace. No shell, no file writes. */
const BUILT_IN = ["Read", "Glob", "Grep"];

const INSTRUCTIONS =
  "You are the editing agent inside Tomada, a video editor. Change the project only through the tomada MCP tools " +
  "(edit_apply, edit_undo and the rest); the user's open timeline shows each edit as it lands. Read files only inside the workspace.";

/**
 * The environment Claude runs with: the process's, then the `env` block of the user's Claude settings over it, as the
 * CLI applies it itself. That block is where a gateway or cloud sign-in lives. Only that block is read: the file's
 * hooks, MCP servers and permissions stay off (settingSources is empty). A missing or unreadable file adds nothing.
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
  private readonly approvals = new Map<string, (allow: boolean) => void>();
  private nextApproval = 1;
  /** Why the query ended, once it has: every later turn fails with it rather than wait on a query that won't answer. */
  dead: string | null = null;
  private readonly keyed: boolean;
  private readonly model: string | undefined;
  /** The models of this turn's answers, a subagent's too. */
  private readonly answered = new Set<string>();

  constructor(run: QueryFn, options: SessionOptions, executable: string | undefined, env: Record<string, string | undefined>) {
    this.keyed = claudeKeyed(env);
    this.model = options.model;
    const canUseTool: CanUseTool = (toolName, input, { signal, title, displayName }) =>
      new Promise((resolve) => {
        const turn = this.turn;
        if (!turn || turn.interrupted) return resolve({ behavior: "deny", message: turn ? "The user stopped the request." : "No turn is running." });
        const approvalId = `a${this.nextApproval++}`;
        const answer = (allow: boolean) => {
          this.approvals.delete(approvalId);
          resolve(allow ? { behavior: "allow", updatedInput: input } : { behavior: "deny", message: "The user declined." });
        };
        this.approvals.set(approvalId, answer);
        signal.addEventListener("abort", () => answer(false), { once: true });
        const detail = typeof input.file_path === "string" ? input.file_path : typeof input.command === "string" ? input.command : undefined;
        turn.emit({ type: "approval.needed", turnId: turn.id, approvalId, title: title ?? displayName ?? splitToolName(toolName).name, ...(detail ? { detail } : {}) });
      });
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
        permissionMode: "default",
        tools: BUILT_IN,
        // Only Tomada's tools skip the question. Reads are left to Claude's own rule, which lets the workspace through
        // and asks (through canUseTool) for anything outside it.
        allowedTools: [`mcp__${TOMADA_SERVER}`],
        settingSources: [],
        strictMcpConfig: true,
        mcpServers: mcpServers(options.mcp),
        canUseTool,
        systemPrompt: { type: "preset", preset: "claude_code", append: INSTRUCTIONS },
      },
    });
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

  approve(approvalId: string, allow: boolean): void {
    this.approvals.get(approvalId)?.(allow);
  }

  async interrupt(): Promise<void> {
    if (!this.turn) return;
    this.turn.interrupted = true;
    for (const answer of [...this.approvals.values()]) answer(false);
    await this.query.interrupt().catch(() => {});
  }

  close(): void {
    for (const answer of [...this.approvals.values()]) answer(false);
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
          turn.emit({ type: "tool.finished", turnId: turn.id, toolId: block.tool_use_id, ok, ...(ok ? {} : { error: text }) });
          const landed = ok && tool ? landedRevision(tool.server, tool.name, text) : null;
          if (landed && tool) turn.emit({ type: "edit.landed", turnId: turn.id, toolId: block.tool_use_id, tool: tool.name, ...landed });
        }
        return;
      }
      case "result":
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

  async open(options: SessionOptions): Promise<AgentSession> {
    // Never the SDK's bundled Claude: Tomada uses the user's own install and sign-in, or none.
    return new ClaudeSession(this.run, options, this.startable(), this.env());
  }
}
