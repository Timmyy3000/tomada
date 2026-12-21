import type { AgentEvent, AgentProvider, AgentSession, ProviderId, SessionOptions } from "./events";

/*
 * The agent host: one session per chat, on the provider the chat uses. The app sends commands and gets back the one
 * event stream, each event marked with its chat. One turn at a time per chat.
 */

export type HostCommand =
  | { cmd: "status" }
  | { cmd: "open"; chatId: string; provider: ProviderId; options: SessionOptions }
  | { cmd: "send"; chatId: string; text: string }
  | { cmd: "approve"; chatId: string; approvalId: string; allow: boolean }
  | { cmd: "interrupt"; chatId: string }
  | { cmd: "close"; chatId: string };

export type HostOutput =
  | AgentEvent
  | { type: "status"; installed: Record<ProviderId, boolean> }
  | { type: "opened"; chatId: string }
  | { type: "error"; chatId: string; message: string };

export class AgentHost {
  private readonly sessions = new Map<string, { session: AgentSession; busy: boolean }>();

  constructor(
    private readonly providers: Record<ProviderId, AgentProvider>,
    private readonly out: (o: HostOutput) => void,
  ) {}

  async handle(c: HostCommand): Promise<void> {
    if (c.cmd === "status") return this.out({ type: "status", installed: { claude: this.providers.claude.installed, codex: this.providers.codex.installed } });
    const fail = (message: string) => this.out({ type: "error", chatId: c.chatId, message });
    const open = this.sessions.get(c.chatId);
    switch (c.cmd) {
      case "open": {
        open?.session.close();
        this.sessions.delete(c.chatId);
        try {
          const session = await this.providers[c.provider].open(c.options);
          this.sessions.set(c.chatId, { session, busy: false });
          this.out({ type: "opened", chatId: c.chatId });
        } catch (e) {
          fail(e instanceof Error ? e.message : String(e));
        }
        return;
      }
      case "send": {
        if (!open) return fail("This chat has no agent session.");
        if (open.busy) return fail("The agent is still working on the last request.");
        open.busy = true;
        try {
          await open.session.send(c.text, (e) => this.out({ ...e, chatId: c.chatId }));
        } finally {
          open.busy = false;
        }
        return;
      }
      case "approve":
        open?.session.approve(c.approvalId, c.allow);
        return;
      case "interrupt":
        await open?.session.interrupt();
        return;
      case "close":
        open?.session.close();
        this.sessions.delete(c.chatId);
        return;
    }
  }

  closeAll(): void {
    for (const { session } of this.sessions.values()) session.close();
    this.sessions.clear();
  }
}
