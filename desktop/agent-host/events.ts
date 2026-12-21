/*
 * The in-app agent's one event stream (decision 0041). Claude (Agent SDK) and Codex (`codex app-server`) both map to
 * these events; the Agent panel renders only them, and its orb states come from the real tool events.
 */

export type ProviderId = "claude" | "codex";

/** What a provider emits for one session. The host adds the chat it belongs to. */
export type ProviderEvent =
  /** The provider's own id for this conversation, to resume it later (Claude session, Codex thread). */
  | { type: "session"; sessionId: string }
  | { type: "turn.started"; turnId: string }
  | { type: "text.delta"; turnId: string; text: string }
  /** `server` is the MCP server for an MCP tool ("tomada" for Tomada's own), absent for a built-in tool. */
  | { type: "tool.started"; turnId: string; toolId: string; name: string; server?: string; input?: unknown }
  | { type: "tool.finished"; turnId: string; toolId: string; ok: boolean; error?: string }
  /** The provider waits for the user: answer with the host's `approve` command. */
  | { type: "approval.needed"; turnId: string; approvalId: string; title: string; detail?: string }
  /** A Tomada edit committed a new revision: the timeline shows it. */
  | { type: "edit.landed"; turnId: string; toolId: string; tool: string; revision?: number }
  /** `signIn`: the provider rejected its sign-in; the app pauses that provider's requests until the user signs in again. */
  | { type: "turn.done"; turnId: string; status: "completed" | "interrupted" | "failed"; error?: string; signIn?: true };

export type AgentEvent = ProviderEvent & { chatId: string };

/** Tomada's MCP server, as sessions name it. */
export const TOMADA_SERVER = "tomada";

const SIGN_IN = /not logged in|\/login|missing environment variable|invalid api key|unauthori[sz]ed|\b401\b|authenticat/i;

/**
 * A failure that is the provider's sign-in (signed out, or a gateway token or key that expired), said without the
 * provider's own text, which can name the user's config (a gateway, a key variable). Anything else passes through.
 */
export function signInError(provider: ProviderId, message: string): string {
  if (!SIGN_IN.test(message)) return message;
  return provider === "claude"
    ? "Claude rejected its sign-in. Check that the claude CLI works in a terminal, and your Claude gateway or key settings."
    : "Codex rejected its sign-in. Check that the codex CLI works in a terminal, and your Codex provider or key settings.";
}

/** A failed turn's error for `turn.done`, flagged when it is the provider's sign-in. */
export function failure(provider: ProviderId, message: string): { error: string; signIn?: true } {
  return SIGN_IN.test(message) ? { error: signInError(provider, message), signIn: true } : { error: message };
}

/** Tomada tools that commit a revision. */
const EDIT_TOOLS = new Set(["edit_apply", "edit_undo"]);

/** The revision a Tomada edit returned, when `tool` is one. Null for any other tool. */
export function landedRevision(server: string | undefined, tool: string, result: string): { revision?: number } | null {
  if (server !== TOMADA_SERVER || !EDIT_TOOLS.has(tool)) return null;
  const m = /"revision"\s*:\s*(\d+)/.exec(result);
  return m ? { revision: Number(m[1]) } : {};
}

/** Where a session reaches Tomada's MCP: a command to start, or a local URL. */
export type McpEndpoint = { command: string; args: string[] } | { url: string; headers?: Record<string, string> };

export interface SessionOptions {
  /** The workspace: the agent reads inside it and nowhere else. */
  cwd: string;
  model?: string;
  effort?: string;
  /** A provider session id from an earlier `session` event. */
  resume?: string;
  /** Tomada's MCP for this session; null for none (tests, or before the app has an engine). */
  mcp: McpEndpoint | null;
}

export interface AgentSession {
  /** Runs one turn, emitting its events until `turn.done`. Resolves after it. */
  send(text: string, emit: (e: ProviderEvent) => void): Promise<void>;
  /** Answers an `approval.needed`. Unknown or answered ids are ignored. */
  approve(approvalId: string, allow: boolean): void;
  /** Stops the turn in progress; it ends with `turn.done` interrupted. */
  interrupt(): Promise<void>;
  close(): void;
}

export interface AgentProvider {
  readonly id: ProviderId;
  /** Whether the user's own install was found. Tomada never offers a provider that isn't installed. */
  readonly installed: boolean;
  open(options: SessionOptions): Promise<AgentSession>;
}

/** Text of a tool result in either provider's shape: a string, MCP content blocks, or anything else as JSON. */
export function resultText(result: unknown): string {
  if (typeof result === "string") return result;
  if (Array.isArray(result)) return result.map((b) => (b && typeof b === "object" && "text" in b ? String((b as { text: unknown }).text) : JSON.stringify(b))).join("\n");
  return result === undefined ? "" : JSON.stringify(result);
}
