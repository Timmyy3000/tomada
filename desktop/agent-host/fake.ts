import type { AgentProvider, AgentSession, ProviderEvent, ProviderId, ProviderModel, SessionOptions } from "./events";

/*
 * A provider that plays a script: for tests of everything above the provider layer, and the panel without a
 * signed-in provider. Each turn plays the next script; an approval step waits for the answer and goes on with the
 * steps for it.
 */

export type FakeStep =
  | { text: string }
  | { tool: string; server?: string; input?: unknown; ok?: boolean; revision?: number }
  | { ask: string; detail?: string; tries?: string; allowed: FakeStep[]; declined: FakeStep[] }
  | { fail: string }
  /** Its program stops in the middle of the turn, or once the turn has ended. */
  | { die: "now" | "after" };

export class FakeProvider implements AgentProvider {
  /** Options each session was opened with. */
  readonly opened: SessionOptions[] = [];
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

  async open(options: SessionOptions): Promise<AgentSession> {
    this.opened.push(options);
    const turns = [...this.turns];
    let n = 0;
    let died: string | null = null;
    let waiting: ((allow: boolean) => void) | null = null;
    let stop: (() => void) | null = null;
    return {
      send: async (_text, emit) => {
        const turnId = `t${++n}`;
        let interrupted = false;
        stop = () => {
          interrupted = true;
          waiting?.(false);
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
            } else {
              const allow = await new Promise<boolean>((resolve) => {
                waiting = resolve;
                emit({ type: "approval.needed", turnId, approvalId: `${turnId}-a${i}`, title: s.ask, ...(s.detail ? { detail: s.detail } : {}), ...(s.tries ? { tries: s.tries } : {}) });
              });
              waiting = null;
              const r = await play(allow ? s.allowed : s.declined);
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
      approve: (_id, allow) => waiting?.(allow),
      interrupt: async () => stop?.(),
      close: () => stop?.(),
      get dead() {
        return died;
      },
    };
  }
}
