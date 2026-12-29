import type { ProviderEvent, ProviderId } from "../../agent-host/events";
import type { AgentActivity, AgentStep, ChatMessage } from "./types";

/** An agent reply before its first event: working, nothing done yet. */
export function agentReply(id: string, at: number): ChatMessage {
  return { id, role: "agent", text: "", at, references: [], activity: { status: "working", steps: [], asks: [], edits: 0 } };
}

const ENDED: Record<"completed" | "interrupted" | "failed", AgentActivity["status"]> = { completed: "done", interrupted: "stopped", failed: "failed" };

/** See AgentStep.does. */
function does(tool: string, input: unknown): AgentStep["does"] {
  const { list, ops } = (input ?? {}) as { list?: unknown; ops?: unknown };
  if (tool === "speech_tighten" && list === true) return "list";
  if (tool === "edit_apply" && Array.isArray(ops) && ops.length > 0 && ops.every((o) => (o as { op?: unknown } | null)?.op === "take_out")) return "take_out";
  return undefined;
}

/** The part of a step's input that says what it is about. Tomada's own tools say it by their name. */
function whatOf(input: unknown): string | undefined {
  if (typeof input === "string") return input || undefined;
  if (Array.isArray(input)) return input.filter((x) => typeof x === "string").join(", ") || undefined;
  const i = (input ?? {}) as Record<string, unknown>;
  for (const key of ["command", "url", "query", "file_path", "notebook_path", "pattern", "path", "skill", "description", "prompt"]) if (typeof i[key] === "string" && i[key]) return i[key];
  return undefined;
}

/** One provider event applied to the reply it belongs to. `by`: whose turn it is. */
export function applyAgentEvent(m: ChatMessage, e: ProviderEvent, by?: ProviderId | null): ChatMessage {
  const a = m.activity;
  if (!a) return m;
  const activity = (next: Partial<AgentActivity>): ChatMessage => ({ ...m, activity: { ...a, ...next } });
  switch (e.type) {
    case "text.delta":
      return { ...m, text: m.text + e.text };
    case "tool.started": {
      const what = e.server === "tomada" ? does(e.name, e.input) : undefined;
      // Text after a tool starts a new paragraph: progress before it doesn't run into the answer.
      return {
        ...activity({ steps: [...a.steps, { id: e.toolId, tool: e.name, ...(e.server ? { server: e.server } : {}), ...(what ? { does: what } : {}), ...(e.server !== "tomada" && whatOf(e.input) ? { what: whatOf(e.input)! } : {}), state: "running" }] }),
        text: m.text && !m.text.endsWith("\n\n") ? `${m.text.trimEnd()}\n\n` : m.text,
      };
    }
    case "tool.progress": {
      // The engine takes one call after the other: it is the first of those that run. Every call ends at 100, also one that says nothing else.
      const step = a.steps.find((s) => s.state === "running" && s.server === "tomada" && s.tool === e.name);
      if (!step || e.percent < 1 || e.percent >= 100 || (step.at?.percent === e.percent && step.at.stage === e.stage)) return m;
      return activity({ steps: a.steps.map((s) => (s === step ? { ...s, at: { percent: e.percent, stage: e.stage } } : s)) });
    }
    case "tool.finished":
      return activity({ steps: a.steps.map(({ at, ...s }) => (s.id !== e.toolId ? { ...s, ...(at ? { at } : {}) } : { ...s, state: e.ok ? "done" : "failed", ...(e.why ? { why: e.why } : {}), ...(e.error ? { error: e.error } : {}), ...(e.output ? { output: e.output } : {}), ...(whatOf(e.input) ? { what: whatOf(e.input)! } : {}) })) });
    case "approval.needed":
      return activity({ asks: [...a.asks, { id: e.approvalId, title: e.title, ...(e.says ? { says: e.says } : {}), ...(e.detail ? { detail: e.detail } : {}), ...(e.more ? { more: e.more } : {}), ...(e.folder ? { folder: true as const } : {}) }] });
    case "question.needed":
      return activity({ asks: [...a.asks, { id: e.approvalId, title: e.questions.map((q) => q.question).join(" "), questions: e.questions }] });
    case "edit.landed":
      return activity({ edits: a.edits + 1, ...(e.revision === undefined ? {} : { landed: [...(a.landed ?? []), e.revision] }) });
    case "turn.done":
      // Whatever was still running or unanswered ended with the turn.
      return activity({
        status: ENDED[e.status],
        steps: a.steps.map(({ at: _, ...s }) => (s.state === "running" ? { ...s, state: e.status === "completed" ? "done" : "failed", ...(e.status === "interrupted" ? { why: "stopped" as const } : {}) } : s)),
        asks: a.asks.map((q) => (q.answer ? q : { ...q, answer: "declined" })),
        ...(e.error ? { error: e.error } : {}),
        ...(by && (e.rejected === "signIn" || e.rejected === "plan") ? { refused: { by, why: e.rejected } } : {}),
      });
    default:
      return m;
  }
}

/** Whether a chat has a turn running: its last reply is still working. */
export function agentWorking(messages: ChatMessage[]): boolean {
  return messages.some((m) => m.activity?.status === "working");
}
