import { describe, expect, it } from "vitest";
import { FakeProvider, type FakeStep } from "../../../agent-host/fake";
import { AgentHost, type HostCommand } from "../../../agent-host/host";
import { AgentLink, promptOf, type ProviderEvent } from "../agent";
import type { ChatMessage } from "../../domain/types";
import type { LineTransport } from "../engine/transport";

/** The real agent host over fake providers, behind an in-memory line transport, as the sidecar would be. */
function setup(turns: FakeStep[][], installed = { claude: true, codex: true }) {
  const claude = new FakeProvider("claude", turns, installed.claude);
  const codex = new FakeProvider("codex", turns, installed.codex);
  const sent: HostCommand[] = [];
  let spawned = 0;
  let exit: () => void = () => {};
  const spawn = async (): Promise<LineTransport> => {
    spawned++;
    let onLine: (l: string) => void = () => {};
    const host = new AgentHost({ claude, codex }, (o) => onLine(JSON.stringify(o)));
    return {
      send: (line) => {
        const c = JSON.parse(line) as HostCommand;
        sent.push(c);
        void host.handle(c);
      },
      onLine: (cb) => (onLine = cb),
      onExit: (cb) => (exit = () => cb(1, "")),
      close: () => {},
    };
  };
  return { link: new AgentLink(spawn, "C:/work"), claude, codex, sent, spawned: () => spawned, exit: () => exit() };
}

const message = (text: string, references: ChatMessage["references"] = []): ChatMessage => ({ id: "m", role: "user", text, at: 0, references });

describe("the app's link to the agent host", () => {
  it("offers only the installed providers' models", async () => {
    expect((await setup([], { claude: true, codex: false }).link.connection()).models.map((m) => m.id)).toEqual(["claude:opus", "claude:sonnet"]);
    expect(await setup([], { claude: false, codex: false }).link.connection()).toEqual({ status: "disconnected", models: [] });
  });

  it("opens the chat's session once, streams each turn, and reopens with the conversation on a new effort", async () => {
    const { link, claude, sent, spawned } = setup([[{ text: "one" }], [{ text: "two" }], [{ text: "three" }]]);
    const events: ProviderEvent[] = [];
    expect(await link.send("c1", message("a"), { id: "claude:opus", effort: "High" }, (e) => events.push(e))).toEqual({ delivered: true });
    expect(events.map((e) => e.type)).toEqual(["session", "turn.started", "text.delta", "turn.done"]);
    await link.send("c1", message("b"), { id: "claude:opus", effort: "High" }, () => {});
    await link.send("c1", message("c"), { id: "claude:opus", effort: "Low" }, () => {});
    expect(sent.filter((c) => c.cmd === "open")).toHaveLength(2);
    expect(claude.opened).toEqual([
      { cwd: "C:/work", mcp: null, model: "opus", effort: "high" },
      { cwd: "C:/work", mcp: null, model: "opus", effort: "low", resume: "fake-session" },
    ]);
    expect(spawned()).toBe(1);
  });

  it("starts a new conversation on another provider, and runs Codex's own default model", async () => {
    const { link, codex } = setup([[{ text: "one" }], [{ text: "two" }]]);
    await link.send("c1", message("a"), { id: "claude:sonnet" }, () => {});
    await link.send("c1", message("b"), { id: "codex:default" }, () => {});
    expect(codex.opened).toEqual([{ cwd: "C:/work", mcp: null }]);
  });

  it("isn't delivered when the provider can't open, and fails a turn the host dropped", async () => {
    const { link, claude, exit } = setup([[{ ask: "Run a command", allowed: [], declined: [] }]]);
    claude.open = async () => {
      throw new Error("Claude isn't installed (not found on PATH).");
    };
    expect(await link.send("c1", message("a"), { id: "claude:opus" }, () => {})).toEqual({ delivered: false, reason: "Not sent. Claude isn't installed (not found on PATH)." });

    const events: ProviderEvent[] = [];
    const turn = link.send("c2", message("a"), { id: "codex:default" }, (e) => {
      events.push(e);
      if (e.type === "approval.needed") exit();
    });
    expect(await turn).toEqual({ delivered: true });
    expect(events.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: expect.stringContaining("stopped unexpectedly") });
  });

  it("sends what the user pointed at with the words", () => {
    expect(promptOf(message("Cut this"))).toBe("Cut this");
    expect(promptOf(message("Cut this", [{ id: "r", target: { kind: "range", start: 330, end: 420, label: "0:11-0:14" } }]))).toBe(
      'Cut this\n\nThe user pointed at these (Tomada ids, times in frames):\n- {"kind":"range","start":330,"end":420,"label":"0:11-0:14"}',
    );
  });
});
