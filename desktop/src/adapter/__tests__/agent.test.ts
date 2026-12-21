import { describe, expect, it } from "vitest";
import { FakeProvider, type FakeStep } from "../../../agent-host/fake";
import type { ProviderModel } from "../../../agent-host/events";
import { AgentHost, type HostCommand } from "../../../agent-host/host";
import { AgentLink, promptOf, type ProviderEvent } from "../agent";
import type { ChatMessage } from "../../domain/types";
import type { LineTransport } from "../engine/transport";
import { McpClient } from "../engine/mcp";
import { FakeTransport, toolResult } from "../engine/__tests__/fakeTransport";

/** The real agent host over fake providers, behind an in-memory line transport, as the sidecar would be. */
function setup(turns: FakeStep[][], installed = { claude: true, codex: true }, list: ProviderModel[] | null = null) {
  const claude = new FakeProvider("claude", turns, installed.claude, list);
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
  it("offers only the installed providers, each with its own default until its list comes", async () => {
    expect((await setup([], { claude: true, codex: false }).link.connection("C:/work/cut.toma")).models).toEqual([{ id: "claude:default", label: "Claude Code default", provider: "Claude Code", efforts: [], isDefault: true }]);
    expect(await setup([], { claude: false, codex: false }).link.connection("C:/work/cut.toma")).toEqual({ status: "disconnected", models: [], installed: { claude: false, codex: false } });
  });

  it("gives a provider's own models, null when it can't say, and opens the session with the exact one, colons and all", async () => {
    const list = [{ model: null, name: "Default", detail: "claude-x", efforts: ["low"], isDefault: true as const }, { model: "us.claude-x-v1:0", name: "X", efforts: ["low", "max"], defaultEffort: "max" }];
    const { link, claude, exit } = setup([[{ text: "one" }], [{ text: "two" }]], { claude: true, codex: true }, list);
    expect(await link.models("C:/work/cut.toma", "claude")).toEqual([
      { id: "claude:default", label: "Default", provider: "Claude Code", detail: "claude-x", efforts: ["low"], isDefault: true },
      { id: "claude:us.claude-x-v1:0", label: "X", provider: "Claude Code", efforts: ["low", "max"], defaultEffort: "max" },
    ]);
    expect(await link.models("C:/work/cut.toma", "codex")).toBeNull();
    // Another model mid-chat keeps the conversation.
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:default" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "claude:us.claude-x-v1:0", effort: "max" }, () => {});
    expect(claude.opened).toEqual([{ cwd: "C:/work", mcp: null }, { cwd: "C:/work", mcp: null, model: "us.claude-x-v1:0", effort: "max", resume: "fake-session" }]);
    // The host goes while it's asked: answered, not left waiting.
    claude.models = () => new Promise(() => {});
    const waiting = link.models("C:/work/cut.toma", "claude");
    await new Promise((r) => setTimeout(r, 0));
    exit();
    expect(await waiting).toBeNull();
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
    emit(JSON.stringify({ type: "mcp.call", callId: "m1", chatId: "c1", method: "tools/call", params: { name: "edit_apply", arguments: {} } }));
    emit(JSON.stringify({ type: "mcp.call", callId: "m2", chatId: "c1", method: "tools/call", params: { name: "boom" } }));
    await new Promise((r) => setTimeout(r, 0));
    expect(ran[0]).toEqual(["tools/call", { name: "edit_apply", arguments: {} }]);
    expect(sent.filter((c) => c.cmd === "mcp.result")).toEqual([
      { cmd: "mcp.result", callId: "m1", result: { structuredContent: { revision: 5 }, isError: false } },
      { cmd: "mcp.result", callId: "m2", error: "The engine stopped." },
    ]);
  });

  /** A host that opens at once and, on send, makes the Tomada calls `calls` lists, then ends the turn when they're answered. */
  function hostMaking(calls: { name: string; arguments: Record<string, unknown> }[], thenCancel?: string) {
    const sent: HostCommand[] = [];
    let emit: (o: object) => void = () => {};
    const transport: LineTransport = {
      send: (line) => {
        const c = JSON.parse(line) as HostCommand;
        sent.push(c);
        if (c.cmd === "open") emit({ type: "opened", chatId: c.chatId });
        if (c.cmd === "send") {
          emit({ type: "turn.started", turnId: "t1", chatId: c.chatId });
          calls.forEach((params, i) => emit({ type: "mcp.call", callId: `m${i + 1}`, chatId: c.chatId, method: "tools/call", params }));
          if (thenCancel) emit({ type: "mcp.cancel", callId: thenCancel });
        }
        if (c.cmd === "mcp.result" && sent.filter((x) => x.cmd === "mcp.result").length === calls.length) emit({ type: "turn.done", turnId: "t1", status: "completed", chatId: "c1" });
      },
      onLine: (cb) => (emit = (o) => cb(JSON.stringify(o))),
      onExit: () => {},
      close: () => {},
    };
    return { sent, transport };
  }

  it("refuses a Tomada call that names a project other than the chat's open one, without running it", async () => {
    const { sent, transport } = hostMaking([
      { name: "edit_apply", arguments: { project: "other/secret.toma", ops: [] } },
      { name: "project_status", arguments: { project: ".\\intro\\cut.toma" } },
    ]);
    const ran: unknown[] = [];
    const link = new AgentLink(async () => transport, async (_m, params) => (ran.push(params), { content: [], isError: false }));
    await link.send("c1", "C:/work/intro/cut.toma", "intro/cut.toma", message("Cut it"), { id: "claude:opus" }, () => {});
    const results = sent.filter((c) => c.cmd === "mcp.result");
    expect(results[0]).toEqual({
      cmd: "mcp.result",
      callId: "m1",
      result: { content: [{ type: "text", text: 'Tomada\'s tools work only on the open project, "intro/cut.toma". "other/secret.toma" isn\'t it.' }], isError: true },
    });
    expect(results[1]).toMatchObject({ callId: "m2", result: { isError: false } });
    expect(ran).toEqual([{ name: "project_status", arguments: { project: ".\\intro\\cut.toma" } }]);
  });

  it("on Stop, never sends an edit queued behind a slow call, and cancels the slow one in the engine", async () => {
    // The agent's engine: answers nothing until told, one call at a time, as the real one does.
    const engine = new FakeTransport();
    const mcp = new McpClient(engine);
    const { sent, transport } = hostMaking([
      { name: "render_png", arguments: { project: "cut.toma" } },
      { name: "edit_apply", arguments: { project: "cut.toma", expected_revision: 3, ops: [] } },
    ]);
    const link = new AgentLink(async () => transport, (method, params, signal) => mcp.forward(method, params, signal));
    const turn = link.send("c1", "C:/work/cut.toma", "cut.toma", message("Render, then cut"), { id: "claude:opus" }, () => {});
    for (let i = 0; i < 50 && !engine.sent.some((m) => m.method === "tools/call"); i++) await new Promise((r) => setTimeout(r, 5));
    expect(engine.sent.filter((m) => m.method === "tools/call").map((m) => m.params?.name)).toEqual(["render_png"]);
    link.interrupt("c1");
    const slow = engine.sent.find((m) => m.method === "tools/call")!;
    expect(engine.sent.at(-1)).toMatchObject({ method: "notifications/cancelled", params: { requestId: slow.id } });
    // The engine answers the cancelled call; the queued edit was never sent.
    engine.emit(toolResult(slow.id!, { error: { code: "cancelled", message: "Cancelled." } }, true));
    await turn;
    expect(engine.sent.filter((m) => m.method === "tools/call").map((m) => m.params?.name)).toEqual(["render_png"]);
    expect(sent.filter((c) => c.cmd === "mcp.result").map((c) => (c as { callId: string }).callId).sort()).toEqual(["m1", "m2"]);
    expect(sent.some((c) => c.cmd === "interrupt")).toBe(true);
  });

  it("aborts a running Tomada call when the host cancels it (the agent dropped the request)", async () => {
    const { sent, transport } = hostMaking([{ name: "render_png", arguments: { project: "cut.toma" } }], "m1");
    const link = new AgentLink(
      async () => transport,
      (_m, _p, signal) => new Promise((_, reject) => signal?.addEventListener("abort", () => reject(new Error("cancelled")))),
    );
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("Render"), { id: "claude:opus" }, () => {});
    expect(sent.find((c) => c.cmd === "mcp.result")).toMatchObject({ callId: "m1", error: "cancelled" });
  });

  it.each(["signIn", "key"] as const)("opens every chat on a provider again after a refusal (%s), resuming only a conversation that had begun", async (rejected) => {
    const opens: { chatId: string; resume?: string }[] = [];
    let emit: (o: object) => void = () => {};
    let reject = false;
    const transport: LineTransport = {
      send: (line) => {
        const c = JSON.parse(line) as HostCommand;
        if (c.cmd === "open") {
          opens.push({ chatId: c.chatId, ...(c.options.resume ? { resume: c.options.resume } : {}) });
          emit({ type: "opened", chatId: c.chatId });
        }
        if (c.cmd !== "send") return;
        emit({ type: "session", sessionId: `s-${c.chatId}`, chatId: c.chatId });
        emit({ type: "turn.done", turnId: "t", chatId: c.chatId, ...(reject ? { status: "failed", error: "Refused.", rejected } : { status: "completed" }) });
      },
      onLine: (cb) => (emit = (o) => cb(JSON.stringify(o))),
      onExit: () => {},
      close: () => {},
    };
    const link = new AgentLink(async () => transport);
    const send = (chat: string) => link.send(chat, "C:/work/cut.toma", "cut.toma", message("x"), { id: "claude:opus" }, () => {});
    await send("c1");
    reject = true;
    await send("c2");
    reject = false;
    await send("c1");
    await send("c2");
    expect(opens).toEqual([{ chatId: "c1" }, { chatId: "c2" }, { chatId: "c1", resume: "s-c1" }, { chatId: "c2" }]);
  });
});
