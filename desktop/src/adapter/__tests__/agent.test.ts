import { beforeEach, describe, expect, it } from "vitest";
import { FakeProvider, type FakeStep } from "../../../agent-host/fake";
import type { FolderSettings, ProviderModel } from "../../../agent-host/events";
import { AgentHost, type HostCommand } from "../../../agent-host/host";
import { AgentLink, promptOf, type ProviderEvent } from "../agent";
import { setAccess, takeBack, useChatRights } from "../chatRights";
import type { ChatMessage } from "../../domain/types";
import type { LineTransport } from "../engine/transport";
import { McpClient } from "../engine/mcp";
import { FakeTransport, toolResult } from "../engine/__tests__/fakeTransport";

/** The real agent host over fake providers, behind an in-memory line transport, as the sidecar would be. */
function setup(turns: FakeStep[][], installed = { claude: true, codex: true }, list: ProviderModel[] | null = null, theirs?: () => FolderSettings | null) {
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
    const host = new AgentHost({ claude, codex }, (o) => onLine(JSON.stringify(o)), { cwd: root.replace(/\/[^/]*$/, ""), mcp: null }, undefined, theirs);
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

beforeEach(() => useChatRights.setState({ access: "ask", told: false, folders: {}, taken: 0 }));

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
      { id: "claude:us.claude-x-v1:0", label: "Claude X", provider: "Claude Code", detail: "us.claude-x-v1:0", efforts: ["low", "max"], defaultEffort: "max" },
    ]);
    expect(await link.models("C:/work/cut.toma", "codex")).toBeNull();
    // Another model mid-chat keeps the conversation.
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:default" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "claude:us.claude-x-v1:0", effort: "max" }, () => {});
    expect(claude.opened).toMatchObject([{ cwd: "C:/work", mcp: null }, { cwd: "C:/work", mcp: null, model: "us.claude-x-v1:0", effort: "max", resume: "fake-session" }]);
    // The host goes while it's asked: answered, not left waiting.
    claude.models = () => new Promise(() => {});
    const waiting = link.models("C:/work/cut.toma", "claude");
    await new Promise((r) => setTimeout(r, 0));
    exit();
    expect(await waiting).toBeNull();
  });

  it("hands over how much is asked, and keeps what the person always allows in this folder, until it is taken back", async () => {
    const ask = (more = true): FakeStep[] => [{ ask: "?", ...(more ? { more: { for: "always", what: "x" } as const, rules: ["Bash(x)"] } : {}), allowed: [], declined: [] }];
    const { link, claude, codex } = setup([ask(), ask(), ask(), ask()]);
    const say = (reply: "once" | "always" | "no", provider = "claude", chat = "c1", folder = "C:/work") => link.send(chat, `${folder}/cut.toma`, "cut.toma", message("a"), { id: `${provider}:default` }, (e) => e.type === "approval.needed" && queueMicrotask(() => link.approve(chat, e.approvalId, reply)));
    await say("once");
    expect(useChatRights.getState().folders).toEqual({});
    await say("always");
    expect(useChatRights.getState().folders).toEqual({ "C:/work": { rules: ["Bash(x)"] } });
    // The session that has it goes on; a new one gets it back as Claude's own rule, in this folder alone, and Codex never.
    expect(claude.opened).toHaveLength(1);
    await say("no", "claude", "c2");
    await say("no", "codex", "c3");
    await say("no", "claude", "c4", "C:/other");
    expect(claude.opened.map((o) => [o.access, o.rules])).toEqual([["ask", undefined], ["ask", ["Bash(x)"]], ["ask", undefined]]);
    expect(codex.opened[0]).not.toHaveProperty("rules");
    // Another access, or a rule taken back, holds from the next request on, in the same conversation.
    setAccess("full");
    await say("no");
    takeBack("C:/work", "Bash(x)");
    await say("no");
    expect(claude.opened.slice(3).map((o) => [o.access, o.rules, o.resume])).toEqual([["full", ["Bash(x)"], "fake-session"], ["full", undefined, "fake-session"]]);
  });

  it("has Codex's sandbox set up, and opens its chats again for that, but not Claude's", async () => {
    const { link, claude, codex } = setup([[{ text: "a" }], [{ text: "b" }]]);
    const says: ("needed" | "ready" | Error)[] = ["needed", new Error("You said no."), "ready"];
    codex.sandbox = async () => {
      const s = says.shift()!;
      if (s instanceof Error) throw s;
      return s;
    };
    const say = (provider: string) => link.send(provider, "C:/work/cut.toma", "cut.toma", message("a"), { id: `${provider}:default` }, () => {});
    await say("claude");
    await say("codex");
    expect(await link.sandbox("C:/work/cut.toma", false)).toEqual({ state: "needed" });
    expect(await link.sandbox("C:/work/cut.toma", true)).toEqual({ state: "failed", error: "You said no." });
    await say("codex");
    expect(codex.opened).toHaveLength(1);
    expect(await link.sandbox("C:/work/cut.toma", true)).toEqual({ state: "ready" });
    await say("claude");
    await say("codex");
    expect([claude.opened.length, codex.opened.map((o) => o.resume)]).toEqual([1, [undefined, "fake-session"]]);
  });

  it("keeps the answer about what a folder brings, for the state it was given for", async () => {
    let mark = "m1";
    const { link, claude } = setup([[{ text: "hi" }]], undefined, null, () => ({ mark, files: [".mcp.json"], starts: true }));
    const asked: string[] = [];
    const say = (reply: "once" | "no", chat: string) => link.send(chat, "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:default" }, (e) => e.type === "approval.needed" && (asked.push(chat), queueMicrotask(() => link.approve(chat, e.approvalId, reply))));
    await say("once", "c1");
    await say("no", "c2");
    mark = "m2";
    await say("no", "c3");
    await say("once", "c4");
    expect(asked).toEqual(["c1", "c3"]);
    expect(claude.opened.map((o) => o.folder)).toEqual([true, true, false, false]);
    expect(useChatRights.getState().folders).toEqual({ "C:/work": { rules: [], brings: { mark: "m2", use: false } } });
  });

  it.each(["claude", "codex"] as const)("goes on with the conversation after %s crashed, in the turn or after it", async (provider) => {
    const s = setup([[{ text: "one" }, { die: "after" }]]);
    const { link, sent } = s;
    const say = async (text: string, chat = "c1") => {
      const events: ProviderEvent[] = [];
      return { result: await link.send(chat, "C:/work/cut.toma", "cut.toma", message(text), { id: `${provider}:default` }, (e) => events.push(e)), end: events.at(-1) };
    };
    expect((await say("a")).end).toMatchObject({ status: "completed" });
    // The dead one is replaced and the request reaches the new one, once.
    expect(await say("b")).toMatchObject({ result: { delivered: true }, end: { status: "completed" } });
    expect(s[provider].opened.map((o) => o.resume)).toEqual([undefined, "fake-session"]);
    expect(sent.map((c) => c.cmd)).toEqual(["open", "send", "send", "open", "send"]);

    // Crashed, or stopped, before it said a word: the providers keep what was asked, so that isn't lost either.
    const early = setup([[{ die: "now" }]]);
    await early.link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: `${provider}:default` }, () => {});
    await early.link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: `${provider}:default` }, () => {});
    expect(early[provider].opened.map((o) => o.resume)).toEqual([undefined, "fake-session"]);

    // One that crashes each time it starts: said, not tried for ever.
    const never = setup([]);
    never[provider].open = async (o) => ({ ...(await new FakeProvider(provider, []).open(o)), dead: "It stopped (exit 9)." });
    expect(await never.link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: `${provider}:default` }, () => {})).toEqual({ delivered: false, reason: "Not sent. It stopped (exit 9)." });
  });

  it.each([
    ["codex", "at its start"],
    ["claude", "when it is asked"],
  ] as const)("begins anew, within the request, when %s says %s that it doesn't have the conversation", async (provider, _when) => {
    const s = setup([[{ text: "one" }, { die: "after" }]]);
    const p = s[provider], open = p.open.bind(p);
    p.open = async (o) => {
      if (!o.resume) return open(o);
      p.opened.push(o);
      if (provider === "codex") throw new Error("no rollout found for thread id fake-session");
      return new FakeProvider(provider, [[{ fail: "No conversation found with session ID: fake-session" }]]).open(o);
    };
    const events: ProviderEvent[] = [];
    const say = (text: string) => s.link.send("c1", "C:/work/cut.toma", "cut.toma", message(text), { id: `${provider}:default` }, (e) => events.push(e));
    await say("a");
    expect(await say("b")).toEqual({ delivered: true });
    expect(p.opened.map((o) => o.resume)).toEqual([undefined, "fake-session", undefined]);
    expect(events.filter((e) => e.type === "turn.done").map((e) => e.type === "turn.done" && e.status)).toEqual(["completed", "completed"]);
  });

  it("starts the host anew for a program installed since, but never under a turn", async () => {
    const { link, spawned } = setup([[{ text: "a" }]]);
    await link.connection("C:/work/cut.toma");
    expect(link.renew("C:/work/cut.toma")).toBe(true);
    await link.connection("C:/work/cut.toma");
    expect(spawned()).toBe(2);
    const turn = link.send("chat-1", "C:/work/cut.toma", "cut.toma", message("Cut"), { id: "claude:default" }, () => {});
    expect(link.renew("C:/work/cut.toma")).toBe(false);
    await turn;
    expect(spawned()).toBe(2);
  });

  it("opens the chat's session once, streams each turn, and reopens with the conversation on a new effort", async () => {
    const { link, claude, sent, spawned } = setup([[{ text: "one" }], [{ text: "two" }], [{ text: "three" }]]);
    const events: ProviderEvent[] = [];
    expect(await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:opus", effort: "High" }, (e) => events.push(e))).toEqual({ delivered: true });
    expect(events.map((e) => e.type)).toEqual(["session", "turn.started", "text.delta", "turn.done"]);
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "claude:opus", effort: "High" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("c"), { id: "claude:opus", effort: "Low" }, () => {});
    expect(sent.filter((c) => c.cmd === "open")).toHaveLength(2);
    expect(claude.opened).toMatchObject([
      { cwd: "C:/work", mcp: null, model: "opus", effort: "high" },
      { cwd: "C:/work", mcp: null, model: "opus", effort: "low", resume: "fake-session" },
    ]);
    expect(spawned()).toBe(1);
  });

  it("starts a new conversation on another provider, and runs Codex's own default model", async () => {
    const { link, codex } = setup([[{ text: "one" }], [{ text: "two" }]]);
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:sonnet" }, () => {});
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("b"), { id: "codex:default" }, () => {});
    expect(codex.opened).toMatchObject([{ cwd: "C:/work", mcp: null }]);
  });

  it("isn't delivered when the provider can't open, and fails a turn the host dropped", async () => {
    const { link, claude, exit } = setup([[{ ask: "Run a command", allowed: [], declined: [] }]]);
    claude.open = async () => {
      throw new Error("Claude isn’t installed (not found on PATH).");
    };
    expect(await link.send("c1", "C:/work/cut.toma", "cut.toma", message("a"), { id: "claude:opus" }, () => {})).toEqual({ delivered: false, reason: "Not sent. Claude isn’t installed (not found on PATH)." });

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
    await link.send("c2", "C:/work/teaser/cut.toma", "cut.toma", message("c"), { id: "claude:opus" }, () => {});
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
    // A group: every layer in it, by its id, what it says and when.
    const group = { kind: "layers", label: "We are", start: 30, end: 100, layers: [{ id: "line-we-1", words: "We", start: 30, end: 100 }, { id: "line-are-2", words: "are", start: 45, end: 100 }] } as const;
    expect(promptOf(message("Cut this", [{ id: "r", target: { ...group, layers: [...group.layers] } }]), "intro/cut.toma")).toContain(`\n- ${JSON.stringify(group)}\n`);
    expect(promptOf(message("Cut this", [{ id: "r", target: { kind: "range", start: 330, end: 420, label: "0:11-0:14" } }]), "intro/cut.toma")).toBe(
      `Cut this\n\nThe user pointed at these (Tomada ids, times in frames):\n- {"kind":"range","start":330,"end":420,"label":"0:11-0:14"}${project}`,
    );
  });

  it("says which scene the user is in, and of what they pointed at which one it is in or shows", () => {
    const keeper = { id: "scene-k3", name: "The lighthouse keeper" };
    const clip = { kind: "clip", clipId: "c1", label: "c1", trackRef: "V1", start: 0, end: 30 } as const;
    const said = promptOf({ ...message("Cut this", [{ id: "a", target: clip, scene: keeper }, { id: "b", target: clip, shows: keeper }]), scene: keeper }, "cut.toma");
    expect(said).toContain('"end":30,"in":{"sequence":"scene-k3","name":"The lighthouse keeper"}}');
    expect(said).toContain('"end":30,"shows":{"sequence":"scene-k3","name":"The lighthouse keeper"}}');
    expect(said).toContain('The user is in the scene "The lighthouse keeper", a timeline of its own in the film: pass `sequence`: "scene-k3" to work in it');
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

  it("says whose call it is, so that the step it makes is signed", async () => {
    const { transport } = hostMaking([{ name: "edit_apply", arguments: { project: "cut.toma", ops: [] } }]);
    const by: unknown[] = [];
    const link = new AgentLink(async () => transport, async (_m, _params, _signal, provider) => (by.push(provider), { content: [], isError: false }));
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("Cut it"), { id: "codex:gpt-a" }, () => {});
    expect(by).toEqual(["codex"]);
  });

  it("marks every call with the message it is made for, and never the same for two", async () => {
    const seen: unknown[] = [];
    const ask = async () => {
      const { transport } = hostMaking([{ name: "edit_undo", arguments: { project: "cut.toma" }, _meta: { progressToken: 7 } } as never, { name: "render_png", arguments: { project: "cut.toma" } }]);
      const link = new AgentLink(async () => transport, async (_m, params) => (seen.push((params as { _meta: object })._meta), { content: [], isError: false }));
      await link.send("c1", "C:/work/cut.toma", "cut.toma", message("Undo that"), { id: "codex:gpt-a" }, () => {});
    };
    await ask();
    await ask();
    const [a, b, c] = seen as Record<string, unknown>[];
    expect(a).toEqual({ progressToken: 7, "tomada/request": expect.stringMatching(/^c1\/.{20,}/) });
    expect(b!["tomada/request"]).toBe(a!["tomada/request"]);
    expect(c!["tomada/request"]).not.toBe(a!["tomada/request"]);
  });

  /** The engine's list, where some tools can be told a version, and what each call was given. */
  const engineOf = (ran: [string, unknown][], answer: (name: string) => object = () => ({ content: [], isError: false })) => async (method: string, params: unknown) => {
    if (method === "tools/list") return { tools: [...["edit_apply", "render_sheet", "branch_create"].map((name) => ({ name, inputSchema: { properties: { project: {}, ...(name === "branch_create" ? {} : { branch: {} }) } } })), { name: "transcribe", inputSchema: { properties: { project: {} } } }] };
    const call = params as { name: string; arguments: unknown };
    ran.push([call.name, call.arguments]);
    return answer(call.name);
  };
  const film = (branch: string, title: string) => ({ project: "cut.toma", branch, title, others: [{ name: "main", title: "Main version" }] });

  it("makes a chat's calls for the version that was open when the person asked, and leaves those that say one", async () => {
    const project = "cut.toma";
    const { transport, sent } = hostMaking([
      { name: "edit_apply", arguments: { project } },
      { name: "edit_apply", arguments: { project, branch: "main" } },
      { name: "render_sheet", arguments: { project, revision: 7 } },
      { name: "transcribe", arguments: { project } },
    ]);
    const ran: [string, unknown][] = [];
    const link = new AgentLink(async () => transport, engineOf(ran));
    await link.send("c1", "C:/work/cut.toma", film("short", "Shorter opening"), message("Cut it"), { id: "codex:gpt-a" }, () => {});
    expect(ran).toEqual([
      ["edit_apply", { project, branch: "short" }],
      ["edit_apply", { project, branch: "main" }],
      ["render_sheet", { project, revision: 7 }],
      ["transcribe", { project }],
    ]);
    const { text } = sent.find((c) => c.cmd === "send") as { text: string };
    expect(text).toContain('The version open in the app is "Shorter opening" (branch "short")');
    expect(text).toContain('There is also "Main version" (branch "main").');
    // A film with one version says nothing of them.
    expect(promptOf(message("Cut it"), project)).toBe('Cut it\n\n(Open project: "cut.toma", the `project` argument of the tomada tools.)');
  });

  it("gives upkeep a version only for what reads one, as the same call by its own name", async () => {
    const project = "cut.toma";
    const { transport } = hostMaking([
      { name: "upkeep", arguments: { do: "cache_status" } },
      { name: "upkeep", arguments: { do: "cache_clear" } },
      { name: "upkeep", arguments: { do: "project_replay", project } },
      { name: "upkeep", arguments: { do: "render_verify", project } },
      { name: "render_verify", arguments: { project } },
      { name: "project_replay", arguments: { project } },
    ]);
    const ran: [string, unknown][] = [];
    const engine = engineOf(ran);
    const listed = async (method: string, params: unknown) => (method === "tools/list" ? { tools: [{ name: "upkeep", inputSchema: { properties: { do: {}, project: {}, branch: {} } } }] } : engine(method, params));
    const link = new AgentLink(async () => transport, listed);
    await link.send("c1", "C:/work/cut.toma", film("short", "Shorter opening"), message("Tidy up"), { id: "codex:gpt-a" }, () => {});
    expect(ran).toEqual([
      ["upkeep", { do: "cache_status" }],
      ["upkeep", { do: "cache_clear" }],
      ["upkeep", { do: "project_replay", project }],
      ["upkeep", { do: "render_verify", project, branch: "short" }],
      ["render_verify", { project, branch: "short" }],
      ["project_replay", { project }],
    ]);
  });

  it("goes on in a version it has made, and tells the app of it", async () => {
    const project = "cut.toma";
    const { transport, sent } = hostMaking([{ name: "branch_create", arguments: { project, name: "new-opening", revision: 4 } }]);
    const ran: [string, unknown][] = [];
    const link = new AgentLink(async () => transport, engineOf(ran, () => ({ content: [{ type: "text", text: '{"name":"new-opening","tip":4}' }], isError: false })));
    const events: ProviderEvent[] = [];
    await link.send("c1", "C:/work/cut.toma", project, message("A new version"), { id: "codex:gpt-a" }, (e) => {
      events.push(e);
      // The next call of the same turn.
      if (e.type === "version.made") void (link as unknown as { forVersion(c: object): Promise<{ params: { arguments: unknown } }> }).forVersion({ chatId: "c1", method: "tools/call", params: { name: "edit_apply", arguments: { project } } }).then((c) => ran.push(["next", c.params.arguments]));
    });
    await new Promise((r) => setTimeout(r, 0));
    expect(events).toContainEqual({ type: "version.made", turnId: "", name: "new-opening" });
    expect(ran).toContainEqual(["next", { project, branch: "new-opening" }]);
    expect(JSON.stringify(sent.find((c) => c.cmd === "mcp.result"))).toContain('are for \\"new-opening\\" from here on');
  });

  it("tells the chat how far a running call is", async () => {
    const { transport } = hostMaking([{ name: "shot_make", arguments: { project: "cut.toma" } }]);
    const link = new AgentLink(async () => transport, async (_m, _params, _signal, _provider, onProgress) => (onProgress!({ percent: 42, stage: "drawing frames" }), { content: [], isError: false }));
    const events: ProviderEvent[] = [];
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("A cup"), { id: "codex:gpt-a" }, (e) => events.push(e));
    expect(events).toContainEqual({ type: "tool.progress", turnId: "", name: "shot_make", percent: 42, stage: "drawing frames" });
  });

  it("says no more of a call that was stopped", async () => {
    const { transport } = hostMaking([{ name: "shot_make", arguments: { project: "cut.toma" } }], "m1");
    const link = new AgentLink(async () => transport, async (_m, _params, signal, _provider, onProgress) => {
      await new Promise((r) => setTimeout(r, 0));
      expect(signal.aborted).toBe(true);
      onProgress!({ percent: 42, stage: "drawing frames" });
      return { content: [], isError: true };
    });
    const events: ProviderEvent[] = [];
    await link.send("c1", "C:/work/cut.toma", "cut.toma", message("A cup"), { id: "codex:gpt-a" }, (e) => events.push(e));
    expect(events.map((e) => e.type)).toEqual(["turn.started", "turn.done"]);
  });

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
      result: { content: [{ type: "text", text: 'Tomada\'s tools work only on this chat\'s project, "intro/cut.toma". "other/secret.toma" isn\'t it.' }], isError: true },
    });
    expect(results[1]).toMatchObject({ callId: "m2", result: { isError: false } });
    expect(ran).toEqual([expect.objectContaining({ name: "project_status", arguments: { project: ".\\intro\\cut.toma" } })]);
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

  it("opens a chat again, with its conversation, once the person signed in anew", async () => {
    const { link, claude, codex } = setup([[{ text: "one" }], [{ text: "two" }]]);
    const say = (chat: string, model: string) => link.send(chat, "C:/work/cut.toma", "cut.toma", message("a"), { id: `${model}:default` }, () => {});
    await say("c1", "claude");
    await say("c2", "codex");
    link.signedInAnew("claude");
    await say("c1", "claude");
    await say("c2", "codex");
    expect(claude.opened.map((o) => o.resume)).toEqual([undefined, "fake-session"]);
    expect(codex.opened).toHaveLength(1);
    // While one is opening: that one has the old sign-in, so it is for this request alone.
    const open = claude.open.bind(claude);
    link.signedInAnew("claude");
    claude.open = async (o) => (link.signedInAnew("claude"), open(o));
    await say("c1", "claude");
    claude.open = open;
    await say("c1", "claude");
    await say("c1", "claude");
    expect(claude.opened).toHaveLength(4);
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

describe.each(["claude", "codex"] as const)("projects in two folders, on %s", (provider) => {
  const A = "C:/work/intro/a.toma";
  const B = "C:/work/teaser/b.toma";
  const model = { id: `${provider}:x` };

  /** The real agent host per folder over fake providers, with each host's output and exit in the test's hands. */
  function two(turns: FakeStep[][], tools?: ConstructorParameters<typeof AgentLink>[1], outside?: ConstructorParameters<typeof AgentLink>[2]) {
    const running: { root: string; closed: boolean; emit: (o: object) => void; exit: () => void; sent: HostCommand[] }[] = [];
    const fake = new FakeProvider(provider, turns);
    const other = new FakeProvider(provider === "claude" ? "codex" : "claude", []);
    const link = new AgentLink(async (root) => {
      let onLine: (l: string) => void = () => {};
      let onExit: () => void = () => {};
      const emit = (o: object) => onLine(JSON.stringify(o));
      const host = new AgentHost({ [provider]: fake, [other.id]: other } as Record<"claude" | "codex", FakeProvider>, emit, { cwd: root.replace(/\/[^/]*$/, ""), mcp: null });
      const run = { root, closed: false, emit, exit: () => onExit(), sent: [] as HostCommand[] };
      running.push(run);
      return {
        send: (line) => {
          const c = JSON.parse(line) as HostCommand;
          run.sent.push(c);
          void host.handle(c);
        },
        onLine: (cb) => (onLine = cb),
        onExit: (cb) => (onExit = () => cb(1, "")),
        // As the native side: closing it ends the process, which then says so.
        close: () => {
          run.closed = true;
          queueMicrotask(() => onExit());
        },
      };
    }, tools, outside);
    return { link, running, fake };
  }
  const tick = () => new Promise((r) => setTimeout(r, 0));
  const types = (events: ProviderEvent[]) => events.map((e) => (e.type === "text.delta" ? e.text : e.type === "turn.done" ? e.status : e.type));
  const asks: FakeStep[][] = [[{ ask: "Go on?", allowed: [{ text: "went on" }], declined: [] }]];

  it("keeps a turn running when a project in another folder opens, hears each only in its own chat, and resumes it after", async () => {
    const { link, running, fake } = two(asks);
    const [a, b]: ProviderEvent[][] = [[], []];
    const turnA = link.send("a1", A, "intro/a.toma", message("a"), model, (e) => a!.push(e));
    await tick();
    await link.connection(B); // the other project opens
    expect(running.map((r) => [r.root, r.closed])).toEqual([[A, false], [B, false]]);
    const turnB = link.send("b1", B, "teaser/b.toma", message("b"), model, (e) => b!.push(e));
    await tick();
    // Both wait, and each answer reaches its own.
    const ask = a!.find((e) => e.type === "approval.needed") as { approvalId: string };
    link.approve("a1", ask.approvalId, "once");
    await turnA;
    expect(types(a!)).toEqual(["session", "turn.started", "approval.needed", "went on", "completed"]);
    expect(types(b!)).toEqual(["session", "turn.started", "approval.needed"]);
    // Its folder's host goes with its last turn, and that doesn't end the other's.
    await tick();
    expect(running.map((r) => r.closed)).toEqual([true, false]);
    link.interrupt("b1");
    await turnB;
    expect(types(b!).at(-1)).toBe("interrupted");

    // Back in the first: a new host, the same conversation.
    const again = link.send("a1", A, "intro/a.toma", message("a2"), model, () => {});
    await tick();
    link.interrupt("a1");
    await again;
    expect(running.map((r) => [r.root, r.closed])).toEqual([[A, true], [B, true], [A, false]]);
    expect(fake.opened.map((o) => [o.cwd, o.resume])).toEqual([["C:/work/intro", undefined], ["C:/work/teaser", undefined], ["C:/work/intro", "fake-session"]]);
  });

  it("keeps a project's host while its chat has something left running, and says so when that ends with a new session", async () => {
    const heard: [string, ProviderEvent][] = [];
    const { link, running, fake } = two([[{ text: "one" }], [{ text: "two" }]], undefined, (chatId, e) => heard.push([chatId, e]));
    await link.send("a1", A, "intro/a.toma", message("a"), model, () => {});
    fake.own[0]!({ type: "background", tasks: [{ id: "b", what: "npm run dev" }] });
    await link.connection(B);
    expect(running.map((r) => r.closed)).toEqual([false, false]);
    // It ends: the host has nothing more to wait for.
    fake.own[0]!({ type: "background", tasks: [] });
    await tick();
    expect(running.map((r) => r.closed)).toEqual([true, false]);

    await link.send("b1", B, "teaser/b.toma", message("b"), model, () => {});
    fake.own.at(-1)!({ type: "background", tasks: [{ id: "c", what: "ping" }] });
    setAccess("full");
    heard.length = 0;
    await link.send("b1", B, "teaser/b.toma", message("b2"), model, () => {});
    expect(heard).toEqual([["b1", { type: "background", tasks: [] }]]);
  });

  it("stops the turn after coming back to its project, on the host that has it", async () => {
    const { link, running } = two(asks);
    const events: ProviderEvent[] = [];
    const turn = link.send("a1", A, "intro/a.toma", message("a"), model, (e) => events.push(e));
    await tick();
    await link.connection(B);
    await link.connection(A);
    // Still the first host, never a second one for the folder; the other's went, idle.
    expect(running.map((r) => [r.root, r.closed])).toEqual([[A, false], [B, true]]);
    link.interrupt("a1");
    await turn;
    expect(types(events).at(-1)).toBe("interrupted");
    expect(running[0]!.sent.filter((c) => c.cmd === "interrupt")).toHaveLength(1);
  });

  it("runs a tool call only on its own chat's project, whichever is open, and tells two hosts' calls apart", async () => {
    const ran: { project: unknown; signal: AbortSignal; done: (r: unknown) => void }[] = [];
    const { link, running } = two(asks, (_m, params, signal) => new Promise((done) => ran.push({ project: (params as { arguments: { project: unknown } }).arguments.project, signal, done })));
    const turns = [link.send("a1", A, "intro/a.toma", message("a"), model, () => {}), link.send("b1", B, "teaser/b.toma", message("b"), model, () => {})];
    await tick();
    const [ha, hb] = running as [(typeof running)[0], (typeof running)[0]];
    // B is open. The same call id from each host: ids are each host's own.
    const call = (h: typeof ha, callId: string, chatId: string, project: string) => h.emit({ type: "mcp.call", callId, chatId, method: "tools/call", params: { name: "edit_apply", arguments: { project } } });
    call(ha, "m1", "a1", "intro/a.toma");
    call(hb, "m1", "b1", "teaser/b.toma");
    call(ha, "m2", "a1", "teaser/b.toma"); // the open project, but not this chat's
    await tick();
    expect(ran.map((r) => r.project)).toEqual(["intro/a.toma", "teaser/b.toma"]);
    const answers = (h: typeof ha) => h.sent.filter((c) => c.cmd === "mcp.result");
    expect(answers(ha)).toEqual([{ cmd: "mcp.result", callId: "m2", result: { content: [{ type: "text", text: 'Tomada\'s tools work only on this chat\'s project, "intro/a.toma". "teaser/b.toma" isn\'t it.' }], isError: true } }]);
    // Cancelling one host's m1 leaves the other's running.
    ha.emit({ type: "mcp.cancel", callId: "m1" });
    expect(ran.map((r) => r.signal.aborted)).toEqual([true, false]);
    ran[1]!.done("edited");
    await tick();
    expect(answers(hb)).toEqual([{ cmd: "mcp.result", callId: "m1", result: "edited" }]);
    link.interrupt("a1");
    link.interrupt("b1");
    await Promise.all(turns);
  });

  it("ends only its own turns when a host goes away", async () => {
    const { link, running } = two(asks);
    const [a, b]: ProviderEvent[][] = [[], []];
    const turnA = link.send("a1", A, "intro/a.toma", message("a"), model, (e) => a!.push(e));
    const turnB = link.send("b1", B, "teaser/b.toma", message("b"), model, (e) => b!.push(e));
    await tick();
    running[0]!.exit();
    await turnA;
    expect(a!.at(-1)).toMatchObject({ type: "turn.done", status: "failed" });
    expect(types(b!)).toEqual(["session", "turn.started", "approval.needed"]);
    link.interrupt("b1");
    await turnB;
  });
});
