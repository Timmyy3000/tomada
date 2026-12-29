import type { AgentProvider, AgentSession, ProviderEvent, ProviderId, ProviderModel, Question, Reply, SessionOptions } from "./events";

/*
 * A provider that plays a script: for tests of everything above the provider layer, and the panel without a
 * signed-in provider. Each turn plays the next script; an approval step waits for the answer and goes on with the
 * steps for it.
 */

export type FakeStep =
  | { text: string }
  | { tool: string; server?: string; input?: unknown; ok?: boolean; revision?: number }
  | { ask: string; detail?: string; more?: { for: "always" | "chat"; what: string }; /** Kept when the answer is "always". */ rules?: string[]; allowed: FakeStep[]; declined: FakeStep[] }
  | { questions: Question[]; answered: FakeStep[] }
  | { fail: string }
  /** Its program stops in the middle of the turn, or once the turn has ended. */
  | { die: "now" | "after" };

export class FakeProvider implements AgentProvider {
  /** Options each session was opened with. */
  readonly opened: SessionOptions[] = [];
  sandbox: NonNullable<AgentProvider["sandbox"]> = async () => "none";
  /** What it was answered, and told to end. */
  readonly answers: unknown[] = [];
  readonly ended: string[] = [];
  /** Lets a session say something outside a request, by the order they were opened. */
  readonly own: ((e: ProviderEvent) => void)[] = [];
  constructor(
    readonly id: ProviderId,
    private readonly turns: FakeStep[][],
    readonly installed = true,
    private readonly list: ProviderModel[] | null = null,
  ) {}

  async models(): Promise<ProviderModel[]> {
    if (!this.list) throw new Error("No list.");
    return this.list;
  }

  async open(options: SessionOptions, own: (e: ProviderEvent) => void = () => {}): Promise<AgentSession> {
    this.opened.push(options);
    this.own.push(own);
    const turns = [...this.turns];
    let n = 0;
    let died: string | null = null;
    let waiting: ((reply: Reply) => void) | null = null;
    let stop: (() => void) | null = null;
    return {
      send: async (_text, emit) => {
        const turnId = `t${++n}`;
        let interrupted = false;
        stop = () => {
          interrupted = true;
          waiting?.("no");
        };
        if (n === 1) emit({ type: "session", sessionId: options.resume ?? "fake-session" });
        emit({ type: "turn.started", turnId });
        const play = async (steps: FakeStep[]): Promise<string | null> => {
          for (const [i, s] of steps.entries()) {
            if (interrupted) return null;
            if ("fail" in s) return s.fail;
            if ("die" in s) {
              died = "It stopped (exit 1).";
              if (s.die === "now") return died;
              continue;
            }
            if ("text" in s) emit({ type: "text.delta", turnId, text: s.text });
            else if ("tool" in s) {
              const toolId = `${turnId}-${i}`;
              const ok = s.ok ?? true;
              emit({ type: "tool.started", turnId, toolId, name: s.tool, ...(s.server ? { server: s.server } : {}), ...(s.input !== undefined ? { input: s.input } : {}) });
              emit({ type: "tool.finished", turnId, toolId, ok, ...(ok ? {} : { error: `${s.tool} failed.` }) } as ProviderEvent);
              if (ok && s.revision !== undefined) emit({ type: "edit.landed", turnId, toolId, tool: s.tool, revision: s.revision });
            } else if ("questions" in s) {
              const reply = await new Promise<Reply>((resolve) => {
                waiting = resolve;
                emit({ type: "question.needed", turnId, approvalId: `${turnId}-a${i}`, questions: s.questions });
              });
              waiting = null;
              const r = await play(reply === "no" ? [] : s.answered);
              if (r !== "") return r;
            } else {
              const reply = await new Promise<Reply>((resolve) => {
                waiting = resolve;
                emit({ type: "approval.needed", turnId, approvalId: `${turnId}-a${i}`, title: s.ask, ...(s.detail ? { detail: s.detail } : {}), ...(s.more ? { more: s.more } : {}) });
              });
              waiting = null;
              if (reply === "always" && s.rules) emit({ type: "rules.added", turnId, rules: s.rules });
              const r = await play(reply !== "no" ? s.allowed : s.declined);
              if (r !== "") return r;
            }
          }
          return "";
        };
        const error = await play(turns.shift() ?? []);
        stop = null;
        if (interrupted) emit({ type: "turn.done", turnId, status: "interrupted" });
        else if (error) emit({ type: "turn.done", turnId, status: "failed", error });
        else emit({ type: "turn.done", turnId, status: "completed" });
      },
      approve: (_id, reply) => waiting?.(reply),
      answer: (_id, answers) => (this.answers.push(answers), waiting?.("once")),
      end: (taskId) => void this.ended.push(taskId),
      interrupt: async () => stop?.(),
      close: () => stop?.(),
      get dead() {
        return died;
      },
    };
  }
}
