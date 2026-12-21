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
  const roots: string[] = [];
  const spawn = async (root: string): Promise<LineTransport> => {
    spawned++;
    roots.push(root);
    let onLine: (l: string) => void = () => {};
    const host = new AgentHost({ claude, codex }, (o) => onLine(JSON.stringify(o)), { cwd: root.replace(/\/[^/]*$/, ""), mcp: null });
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
  return { link: new AgentLink(spawn), claude, codex, sent, roots, spawned: () => spawned, exit: () => exit() };
}

const message = (text: string, references: ChatMessage["references"] = []): ChatMessage => ({ id: "m", role: "user", text, at: 0, references });

describe("the app's link to the agent host", () => {
  it("offers only the installed providers' models", async () => {
    expect((await setup([], { claude: true, codex: false }).link.connection("C:/work/cut.toma")).models.map((m) => m.id)).toEqual(["claude:opus", "claude:sonnet"]);
    expect(await setup([], { claude: false, codex: false }).link.connection("C:/work/cut.toma")).toEqual({ status: "disconnected", models: [] });
  });

  it("opens the chat's session once, streams each turn, and reopens with the conversation on a new effort", async () => {
    const { link, claude, sent, spawned } = setup([[{ text: "one" }], [{ text: "two" }], [{ text: "three" }]]);
    const events: ProviderEvent[] = [];
    expect(await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:opus", effort: "High" }, (e) => events.push(e))).toEqual({ delivered: true });
    expect(events.map((e) => e.type)).toEqual(["session", "turn.started", "text.delta", "turn.done"]);
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "claude:opus", effort: "High" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("c"), { id: "claude:opus", effort: "Low" }, () => {});
    expect(sent.filter((c) => c.cmd === "open")).toHaveLength(2);
    expect(claude.opened).toEqual([
      { cwd: "C:/work", mcp: null, model: "opus", effort: "high" },
      { cwd: "C:/work", mcp: null, model: "opus", effort: "low", resume: "fake-session" },
    ]);
    expect(spawned()).toBe(1);
  });

  it("starts a new conversation on another provider, and runs Codex's own default model", async () => {
    const { link, codex } = setup([[{ text: "one" }], [{ text: "two" }]]);
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:sonnet" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "codex:default" }, () => {});
    expect(codex.opened).toEqual([{ cwd: "C:/work", mcp: null }]);
  });

  it("isn't delivered when the provider can't open, and fails a turn the host dropped", async () => {
    const { link, claude, exit } = setup([[{ ask: "Run a command", allowed: [], declined: [] }]]);
    claude.open = async () => {
      throw new Error("Claude isn't installed (not found on PATH).");
    };
    expect(await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:opus" }, () => {})).toEqual({ delivered: false, reason: "Not sent. Claude isn't installed (not found on PATH)." });

    const events: ProviderEvent[] = [];
    const turn = link.send("c2", "C:/work/cut.toma", "cut.toma", message("a"), { id: "codex:default" }, (e) => {
      events.push(e);
      if (e.type === "approval.needed") exit();
    });
    expect(await turn).toEqual({ delivered: true });
    expect(events.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: expect.stringContaining("stopped unexpectedly") });
  });

  it("holds back a request stopped while its session opens, and the next one goes out", async () => {
    const { link, sent } = setup([[{ text: "one" }]]);
    const events: ProviderEvent[] = [];
    const turn = link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:opus" }, (e) => events.push(e));
    link.interrupt("c1");
    expect(await turn).toEqual({ delivered: true });
    expect(events).toEqual([{ type: "turn.done", turnId: "", status: "interrupted" }]);
    expect(sent.some((c) => c.cmd === "send")).toBe(false);
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "claude:opus" }, () => {});
    expect(sent.filter((c) => c.cmd === "send")).toHaveLength(1);
  });

  it("starts the host for the open project, and again in another folder's", async () => {
    const { link, roots, claude } = setup([[{ text: "one" }], [{ text: "two" }]]);
    await link.send("c1", "C:/work/intro/cut.toma", "cut.toma", message("a"), { id: "claude:opus" }, () => {});
    await link.send("c1", "C:/work/intro/cut.toma", "cut.toma", message("b"), { id: "claude:opus" }, () => {});
    await link.send("c1", "C:/work/teaser/cut.toma", "cut.toma", message("c"), { id: "claude:opus" }, () => {});
    expect(roots).toEqual(["C:/work/intro/cut.toma", "C:/work/teaser/cut.toma"]);
    expect(claude.opened.map((o) => [o.cwd, o.resume])).toEqual([
      ["C:/work/intro", undefined],
      ["C:/work/teaser", undefined],
    ]);
  });

  it("keeps one host and every chat's session for two projects in one folder", async () => {
    const { link, roots, claude, spawned } = setup([[{ text: "one" }], [{ text: "two" }], [{ text: "three" }]]);
    await link.send("c1", "C:/work/intro/a.toma", "a.toma", message("a"), { id: "claude:opus" }, () => {});
    await link.send("c2", "C:/work/intro/b.toma", "b.toma", message("b"), { id: "claude:opus" }, () => {});
    await link.send("c1", "C:/work/intro/a.toma", "a.toma", message("c"), { id: "claude:opus", effort: "Low" }, () => {});
    expect(spawned()).toBe(1);
    expect(roots).toEqual(["C:/work/intro/a.toma"]);
    // c1 reopens on a new effort with its conversation: its session survived the other project's turn.
    expect(claude.opened.map((o) => [o.cwd, o.resume])).toEqual([
      ["C:/work/intro", undefined],
      ["C:/work/intro", undefined],
      ["C:/work/intro", "fake-session"],
    ]);
  });

  it("sends what the user pointed at with the words", () => {
    const project = '\n\n(Open project: "intro/cut.toma", the `project` argument of the tomada tools.)';
    expect(promptOf(message("Cut this"), "intro/cut.toma")).toBe(`Cut this${project}`);
    expect(promptOf(message("Cut this", [{ id: "r", target: { kind: "range", start: 330, end: 420, label: "0:11-0:14" } }]), "intro/cut.toma")).toBe(
      `Cut this\n\nThe user pointed at these (Tomada ids, times in frames):\n- {"kind":"range","start":330,"end":420,"label":"0:11-0:14"}${project}`,
    );
  });

  it("runs the agent's Tomada tool calls on the app's engine and answers the host that asked", async () => {
    const sent: HostCommand[] = [];
    let emit: (l: string) => void = () => {};
    const transport: LineTransport = {
      send: (line) => {
        const c = JSON.parse(line) as HostCommand;
        sent.push(c);
        if (c.cmd === "status") emit(JSON.stringify({ type: "status", installed: { claude: true, codex: false } }));
      },
      onLine: (cb) => (emit = cb),
      onExit: () => {},
      close: () => {},
    };
    const ran: [string, unknown][] = [];
    const link = new AgentLink(
      async () => transport,
      async (method, params) => {
        ran.push([method, params]);
        if ((params as { name?: string }).name === "boom") throw new Error("The engine stopped.");
        return { structuredContent: { revision: 5 }, isError: false };
      },
    );
    await link.connection("C:/work/cut.toma");
    emit(JSON.stringify({ type: "mcp.call", callId: "m1", method: "tools/call", params: { name: "edit_apply", arguments: { project: "cut.toma" } } }));
    emit(JSON.stringify({ type: "mcp.call", callId: "m2", method: "tools/call", params: { name: "boom" } }));
    await new Promise((r) => setTimeout(r, 0));
    expect(ran[0]).toEqual(["tools/call", { name: "edit_apply", arguments: { project: "cut.toma" } }]);
    expect(sent.filter((c) => c.cmd === "mcp.result")).toEqual([
      { cmd: "mcp.result", callId: "m1", result: { structuredContent: { revision: 5 }, isError: false } },
      { cmd: "mcp.result", callId: "m2", error: "The engine stopped." },
    ]);
  });
});
