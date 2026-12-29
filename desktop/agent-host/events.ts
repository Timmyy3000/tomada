/*
 * The in-app agent's one event stream (decision 0041). Claude (Agent SDK) and Codex (`codex app-server`) both map to
 * these events; the Agent panel renders only them, and its orb states come from the real tool events.
 */

import { modelName } from "./modelName";

export type ProviderId = "claude" | "codex";

/** The longest a call of Tomada's tools may take: one that downloads a model or listens to a long recording. */
export const LONGEST_CALL_MS = 4 * 3600_000;
/**
 * What the providers are told to wait. Left alone Claude gives a call up after a minute without an answer, and the bridge
 * answers when the call is done; Codex's own limit is documented as a minute too. Longer than the app waits, so that its
 * words are the ones the agent reads.
 */
export const PROVIDER_WAITS_MS = LONGEST_CALL_MS + 60_000;

/** One question with its choices. The user can also write something else. */
export interface Question {
  id: string;
  question: string;
  /** A word or two on what it is about. */
  header?: string;
  options: { label: string; description?: string }[];
  /** More than one can be chosen. */
  several?: true;
  /** What is written stays hidden, as a password. */
  secret?: true;
}
/** What the user chose or wrote, by the question's id. */
export type Answers = Record<string, string[]>;

/** More of a tool's output than this isn't handed on: its end, where a command says how it went. */
const OUTPUT_MOST = 20_000;
export const outputOf = (text: string): { output?: string } => {
  const t = text.trimEnd();
  return t ? { output: t.length > OUTPUT_MOST ? `…\n${t.slice(-OUTPUT_MOST)}` : t } : {};
};

/** What a provider emits for one session. The host adds the chat it belongs to. */
export type ProviderEvent =
  /** The provider's own id for this conversation, to resume it later (Claude session, Codex thread). */
  | { type: "session"; sessionId: string }
  /** `own`: nobody asked for it. Something it left running has ended, and it goes on with that. */
  | { type: "turn.started"; turnId: string; own?: true }
  | { type: "text.delta"; turnId: string; text: string }
  /** `server` is the MCP server for an MCP tool ("tomada" for Tomada's own), absent for a built-in tool. */
  | { type: "tool.started"; turnId: string; toolId: string; name: string; server?: string; input?: unknown }
  /** `why`: it failed only because the user said no, or stopped it. `output`: what it said, of any tool but Tomada's own. `input`: where only the end tells what it was, as a page Codex opened. */
  | { type: "tool.finished"; turnId: string; toolId: string; ok: boolean; why?: "declined" | "stopped"; error?: string; output?: string; input?: unknown }
  /** How far a running call of Tomada's tools is. The app says so itself: it makes those calls, and the providers don't pass it on. */
  | { type: "tool.progress"; turnId: string; name: string; percent: number; stage: string }
  /** The agent made a new version of the film, by the engine's name for it. From the app too, for the same reason. */
  | { type: "version.made"; turnId: string; name: string }
  /**
   * The provider waits for the user: answer with the host's `approve` command. `more`: the provider can also stop asking,
   * always or for this chat, and what it then lets through, which can be more than what it asks about. `folder`: not the provider asks but Tomada, whether to use what
   * the project's folder brings (folder.ts); the answer is for this mark of it. `says`: what the agent says it is for, in
   * its own words, which nobody has checked: `detail` is what it really does.
   */
  | { type: "approval.needed"; turnId: string; approvalId: string; title: string; says?: { by: "Claude" | "Codex"; words: string }; detail?: string; more?: { for: "always" | "chat"; what: string }; folder?: string }
  /** The agent asks the user something with choices: answer with the host's `answer` command, or `approve` with a "no" to leave it. */
  | { type: "question.needed"; turnId: string; approvalId: string; questions: Question[] }
  /** All that the agent left running and that still runs, whenever that changes. Each can be ended with the host's `end` command. */
  | { type: "background"; tasks: { id: string; what: string }[] }
  /** An "always" that Claude Code leaves to Tomada to keep: its own rules, handed back to it from then on (SessionOptions.rules). */
  | { type: "rules.added"; turnId: string; rules: string[] }
  /** A Tomada edit committed a new revision: the timeline shows it. */
  | { type: "edit.landed"; turnId: string; toolId: string; tool: string; revision?: number }
  /**
   * `rejected`: the provider refused the user. "signIn": it isn't signed in, which its own CLI's login puts right.
   * "plan": it is, with an account whose plan doesn't include it. "key": a gateway or key setting, which a login can't. "model": it has no such model for this user.
   */
  | { type: "turn.done"; turnId: string; status: "completed" | "interrupted" | "failed"; /** Those that answered, as the program names them. */ models?: string[]; error?: string; rejected?: "signIn" | "plan" | "key" | "model" };

export type AgentEvent = ProviderEvent & { chatId: string };

/** Tomada's MCP server, as sessions name it. */
export const TOMADA_SERVER = "tomada";

const REJECTED = /not logged in|\/login|missing environment variable|(invalid|incorrect) (x-)?api[- ]key|unauthori[sz]ed|\b401\b|authenticat/i;

/** An account that can't use it at all. */
const NO_PLAN = /does(n't| not) have access to claude(?!-)|\b(pro|plus|paid) (plan |subscription )?(is|are) required\b|\brequires? an? (paid|pro|plus|chatgpt|claude)\b.{0,30}\b(plan|subscription)\b/i;
/** About something else: a limit that is used up, which passes, one model, or what an organisation allows. Said in their words. */
const NOT_THE_PLAN = /\b(model|context|limit|usage|organi[sz]ation|workspace|administrator)\b/i;

/**
 * Whether a failure is the provider refusing the user, and what would put it right: "signIn" when its own login can,
 * "key" when it can't (a gateway token, an API key or the variable that holds one). `keyed`: the provider is set up
 * with a gateway or key, which decides the messages that fit both, a bare 401 above all. Null for any other failure.
 */
export function rejection(message: string, keyed: boolean): "signIn" | "plan" | "key" | null {
  if (!keyed && NO_PLAN.test(message) && !NOT_THE_PLAN.test(message)) return "plan";
  if (!REJECTED.test(message)) return null;
  if (/missing environment variable/i.test(message)) return "key";
  if (/not logged in/i.test(message)) return "signIn";
  if (keyed) return "key";
  // Claude with no key set says "Invalid API key · Run /login" when it is signed out; without that hint it's a key.
  return /api[- ]key/i.test(message) && !/\/login/i.test(message) ? "key" : "signIn";
}

/** The model isn't there for this user: a gateway's words ("unknown provider for model x"), then the providers' own. */
const NO_MODEL = /unknown provider for model|model[_ ]not[_ ]found|not_found_error.*\bmodel\b|issue with the selected model|\bmodel\b.{0,80}\b(does not exist|doesn't exist|is not supported|is not available)/i;

/**
 * A failed turn's error for `turn.done`. A refusal is said without the provider's own text, which can name the user's
 * config (a gateway, a key variable), and marked with what would put it right. Anything else passes through.
 */
export function failure(provider: ProviderId, message: string, keyed: boolean, model?: string, noModel = false): { error: string; rejected?: "signIn" | "plan" | "key" | "model" } {
  const rejected = noModel ? null : rejection(message, keyed);
  if (!rejected && !noModel && !NO_MODEL.test(message)) return { error: message };
  const [name, cli, set] = provider === "claude" ? ["Claude Code", "claude", "gateway"] : ["Codex", "codex", "provider"];
  if (!rejected) return { error: `${model ? `The model ${modelName(model)}` : "The default model"} isn't available to ${name} here. Choose another model, then send again.`, rejected: "model" };
  const error =
    rejected === "signIn"
      ? `${name} isn't signed in. Sign in, then send again.`
      : rejected === "plan"
        ? `This account can't use ${name}. It needs a paid plan.`
        : `${name} rejected its sign-in. Check that the ${cli} CLI works in a terminal, and your ${name} ${set} or key settings.`;
  return { error, rejected };
}

/** Tomada tools that commit a revision. */
const EDIT_TOOLS = new Set(["edit_apply", "edit_undo", "captions_make", "speech_tighten"]);

/** The revision a Tomada edit returned, when `tool` is one. Null for any other tool. */
export function landedRevision(server: string | undefined, tool: string, result: string): { revision?: number } | null {
  if (server !== TOMADA_SERVER || !EDIT_TOOLS.has(tool)) return null;
  // It only lists, or found nothing to take out: the revision is the one that was there, and there is no new state.
  if (tool === "speech_tighten" && !/"state_hash"\s*:/.test(result)) return null;
  const m = /"revision"\s*:\s*(\d+)/.exec(result);
  return m ? { revision: Number(m[1]) } : {};
}

/** Where a session reaches Tomada's MCP: a command to start, or a local URL. */
export type McpEndpoint = { command: string; args: string[] } | { url: string; headers?: Record<string, string> };

/** What a project's folder, or one above it, brings for the agent (folder.ts). */
export interface FolderSettings {
  /**
   * What the person's answer is for. It changes when something changes that can start a program, not with the words:
   * people and agents write those all the time.
   */
  mark: string;
  /** What there is, as seen from the project's folder. */
  files: string[];
  /** Whether any of it can start a program. */
  starts: boolean;
}

/** How much the agent does without asking: "ask" as the provider asks by default, "full" never. */
export type Access = "ask" | "full";

/** The user's answer to a question. */
export type Reply = "once" | "always" | "no";

export interface SessionOptions {
  /** The project's folder: the agent starts there, and may write there without asking. */
  cwd: string;
  /** "ask" unless the user chose otherwise. */
  access?: Access;
  /** Claude Code's own rules that the user said "always" to in this folder. */
  rules?: string[];
  /** Whether the settings, servers and words that the folder brings are used. Not unless the user said so. */
  folder?: boolean;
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
  approve(approvalId: string, reply: Reply): void;
  /** Answers a `question.needed`. */
  answer(approvalId: string, answers: Answers): void;
  /** Ends one thing it left running (`background`). */
  end(taskId: string): void;
  /** Stops the turn in progress; it ends with `turn.done` interrupted. */
  interrupt(): Promise<void>;
  close(): void;
  /** Why its program ended by itself, a crash as a rule: no turn runs in it any more. Null while it runs. */
  readonly dead: string | null;
}

/** `work`, or a rejection as soon as `signal` aborts. */
export function unlessAborted<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  const aborted = new Promise<never>((_, reject) => {
    const stop = () => reject(new Error("Stopped waiting for an answer."));
    if (signal.aborted) stop();
    else signal.addEventListener("abort", stop, { once: true });
  });
  return Promise.race([work, aborted]);
}

/** A model the user's own install offers, as it reports it. */
export interface ProviderModel {
  /** What a session is opened with: the exact model. Null for the provider's own default, which opens with none. */
  model: string | null;
  /** The provider's display name for it. */
  name: string;
  /** The exact model behind a name that doesn't say it ("Opus" → "claude-opus-5-6"). */
  detail?: string;
  /** Effort levels as the provider names them, lowest first; none when it has no effort. */
  efforts: string[];
  /** The effort it runs at when none is chosen, where the provider says. */
  defaultEffort?: string;
  /** The one the provider runs when the user hasn't chosen. */
  isDefault?: true;
  /** It runs on a key, gateway or local model of the user's own, not on the provider's login: what its login says doesn't matter then. */
  ownKey?: true;
}

/** Codex's own sandbox on Windows: "none" where there is nothing to set up, as on a Mac. */
export type Sandbox = "none" | "needed" | "ready";

export interface AgentProvider {
  readonly id: ProviderId;
  /** Whether its commands can run shut in on this computer. `setUp`: with that done first, which Windows asks the user about. Rejects with why it couldn't. */
  sandbox?(cwd: string, setUp: boolean, signal: AbortSignal): Promise<Sandbox>;
  /**
   * The models this user can choose, asked of the install itself. Rejects when it can't say, or when `signal` aborts:
   * what it started to ask is stopped by then either way.
   */
  models(cwd: string, signal: AbortSignal): Promise<ProviderModel[]>;
  /** Whether the user's own install was found. Tomada never offers a provider that isn't installed. */
  readonly installed: boolean;
  /** `own` hears what happens outside a request: a turn the agent begins by itself, and what still runs. */
  open(options: SessionOptions, own: (e: ProviderEvent) => void): Promise<AgentSession>;
}

/** What a "Don't allow" means, said to an agent: left to itself, it goes for the same thing another way. */
export const NO = "They said no to the thing itself, not only to this way. Don't try to reach the same thing another way. Do what you can without it, and tell them what is missing because of that, or ask.";

/** A command so long that "always" for exactly this one is worth nothing: it never comes the same again. */
export const onceOnly = (command: string): boolean => command.length > 80 || command.includes("\n");

/**
 * What both agents are told beside the user's own instructions: where the film is changed, and that all else is theirs to
 * use. The rest about Tomada comes with its tools (bridge.ts).
 */
export const INTRODUCTION =
  "You are the agent in the chat of Tomada, a video editor. The user sees their film's timeline beside this chat, and every edit in it as it lands. " +
  "Change the film only through the tomada tools (edit_apply, edit_undo and the rest), never by writing to its .toma file: only then the user can undo an edit and change it by hand. " +
  "Use everything else you have around that: look something up, open a page, fetch a picture or a sound, draw one with a script, convert a file. Save what belongs in the film in the project's folder, then bring it in with media_import or asset_import. " +
  "To cut, trim, mix or put something over the film, use the tomada tools and not ffmpeg. Fetch only what the user may use, and say where it came from. " +
  "Keep helper files, such as scripts, previews and downloads you still choose from, in a folder called work in the project's folder and not in the system's temporary one, and delete there what you made and the film doesn't use in the end. " +
  `When the user doesn't allow something: ${NO}`;

/** Text of a tool result in either provider's shape: a string, MCP content blocks, or anything else as JSON. */
export function resultText(result: unknown): string {
  if (typeof result === "string") return result;
  if (Array.isArray(result)) return result.map((b) => (b && typeof b === "object" && "text" in b ? String((b as { text: unknown }).text) : JSON.stringify(b))).join("\n");
  return result === undefined ? "" : JSON.stringify(result);
}
