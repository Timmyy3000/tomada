import { describe, expect, it } from "vitest";
import { codexModels, CodexProvider, codexVersion, LOCKED_FEATURES, type CodexProcess } from "../codex";
import type { ProviderEvent } from "../events";

/** A scripted `codex app-server`: answers the session's setup, and lets the test send what Codex would. */
function fakeCodex(features = LOCKED_FEATURES.map((name) => ({ name, enabled: false })), userAgent = "codex/0.179.0 (Windows 10.0.26300; x86_64)", config: Record<string, unknown> = {}, pages: Record<string, unknown> = {}, more: Record<string, unknown> = {}) {
  const sent: { id?: number; method?: string; params?: Record<string, unknown>; result?: unknown }[] = [];
  let onLine: (l: string) => void = () => {};
  let onClose: (r: string) => void = () => {};
  let killed = false;
  const results: Record<string, unknown> = {
    initialize: { userAgent, codexHome: "/h", platformFamily: "windows", platformOs: "windows" },
    "experimentalFeature/list": { data: [{ name: "steer", enabled: true }, ...features], nextCursor: null },
    "config/read": { config: { mcp_servers: { node_repl: { command: "node" }, pencil: { url: "http://x" } }, ...config }, origins: {} },
    "thread/start": { thread: { id: "th-1" }, sandbox: { type: "readOnly", networkAccess: false }, approvalPolicy: "on-request" },
    "thread/resume": { thread: { id: "th-old" } },
    "turn/start": { turn: { id: "tu-1" } },
    "turn/interrupt": {},
    "mcpServerStatus/list": { data: [{ name: "node_repl", runtimeStatus: "disabled" }, { name: "tomada", runtimeStatus: "ready" }], nextCursor: null },
    ...more,
  };
  const proc: CodexProcess = {
    write: (line) => {
      const msg = JSON.parse(line);
      sent.push(msg);
      if (msg.method === "model/list") return void Promise.resolve().then(() => onLine(JSON.stringify({ id: msg.id, result: pages[msg.params.cursor ?? ""] })));
      if (msg.method && msg.id !== undefined && msg.method in results) void Promise.resolve().then(() => onLine(JSON.stringify({ id: msg.id, result: results[msg.method] })));
    },
    onLine: (f) => (onLine = f),
    onClose: (f) => (onClose = f),
    kill: () => (killed = true),
  };
  return {
    proc,
    sent,
    killed: () => killed,
    notify: (method: string, params: unknown) => onLine(JSON.stringify({ method, params })),
    reply: (id: number, result: unknown) => onLine(JSON.stringify({ id, result })),
    ask: (id: number, method: string, params: unknown) => onLine(JSON.stringify({ id, method, params })),
    close: (reason: string) => onClose(reason),
  };
}

const flush = async () => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};

describe("Codex through codex app-server", () => {
  it("says which model answered, as Codex named it for the thread", async () => {
    const codex = fakeCodex(undefined, undefined, undefined, undefined, { "thread/start": { thread: { id: "th-1" }, model: "gpt-5.5", sandbox: { type: "readOnly", networkAccess: false }, approvalPolicy: "on-request" } });
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const sent = session.send("hi", (e) => void events.push(e));
    await flush();
    codex.notify("model/rerouted", { threadId: "th-1", turnId: "tu-1", fromModel: "gpt-5.5", toModel: "gpt-5.5-mini" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await sent;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "completed", models: ["gpt-5.5", "gpt-5.5-mini"] });
  });

  it("starts a read-only thread with no shell and only Tomada's MCP, and maps a turn to the event stream", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", model: "gpt-5.5", mcp: { command: "tomada-mcp", args: ["--root", "C:/work"] } });
    expect(codex.sent.map((m) => m.method)).toEqual(["initialize", "initialized", "config/read", "thread/start", "experimentalFeature/list"]);
    expect(codex.sent[4]!.params).toEqual({ threadId: "th-1", cursor: null, limit: 200 });
    expect(codex.sent[2]!.params).toEqual({ cwd: "C:/work" });
    const { config, ...thread } = codex.sent[3]!.params as { config: Record<string, unknown> };
    expect(thread).toEqual({ cwd: "C:/work", approvalPolicy: "on-request", sandbox: "read-only", model: "gpt-5.5" });
    expect(config).toMatchObject({
      web_search: "disabled",
      "features.shell_tool": false,
      "features.view_image": false,
      "mcp_servers.node_repl.enabled": false,
      "mcp_servers.pencil.enabled": false,
      "mcp_servers.tomada": { command: "tomada-mcp", args: ["--root", "C:/work"], default_tools_approval_mode: "approve", tool_timeout_sec: 14_460 },
    });
    expect(Object.keys(config)).toHaveLength(LOCKED_FEATURES.length + 4);

    const events: ProviderEvent[] = [];
    const done = session.send("Cut the pause", (e) => events.push(e));
    await flush();
    expect(codex.sent.at(-1)).toMatchObject({ method: "turn/start", params: { threadId: "th-1", input: [{ type: "text", text: "Cut the pause", text_elements: [] }] } });
    const on = { threadId: "th-1", turnId: "tu-1" };
    codex.notify("item/agentMessage/delta", { ...on, itemId: "m1", delta: "Cutting it." });
    codex.notify("item/started", { ...on, item: { type: "mcpToolCall", id: "i1", server: "tomada", tool: "edit_apply", status: "inProgress", arguments: { ops: [] } } });
    codex.notify("item/completed", { ...on, item: { type: "mcpToolCall", id: "i1", server: "tomada", tool: "edit_apply", status: "completed", result: { content: [{ type: "text", text: '{"revision": 12}' }] }, error: null } });
    codex.notify("item/completed", { ...on, item: { type: "agentMessage", id: "m1", text: "Cutting it." } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await done;
    expect(events).toEqual([
      { type: "session", sessionId: "th-1" },
      { type: "turn.started", turnId: "tu-1" },
      { type: "text.delta", turnId: "tu-1", text: "Cutting it." },
      { type: "tool.started", turnId: "tu-1", toolId: "i1", name: "edit_apply", server: "tomada", input: { ops: [] } },
      { type: "tool.finished", turnId: "tu-1", toolId: "i1", ok: true },
      { type: "edit.landed", turnId: "tu-1", toolId: "i1", tool: "edit_apply", revision: 12 },
      { type: "turn.done", turnId: "tu-1", status: "completed" },
    ]);
  });

  it("fails closed: refuses a thread whose locked features Codex doesn't know or left on, and an older version", async () => {
    const unknown = fakeCodex(LOCKED_FEATURES.filter((f) => f !== "shell_tool").map((name) => ({ name, enabled: false })));
    await expect(new CodexProvider(() => unknown.proc).open({ cwd: "C:/work", mcp: null })).rejects.toThrow("This Codex version isn't supported yet. Tomada couldn't turn off: shell_tool.");
    expect(unknown.killed()).toBe(true);

    const on = fakeCodex(LOCKED_FEATURES.map((name) => ({ name, enabled: name === "view_image" })));
    await expect(new CodexProvider(() => on.proc).open({ cwd: "C:/work", mcp: null })).rejects.toThrow("Tomada couldn't turn off: view_image.");

    const old = fakeCodex(undefined, "codex/0.177.3 (Windows)");
    await expect(new CodexProvider(() => old.proc).open({ cwd: "C:/work", mcp: null })).rejects.toThrow("This Codex version isn't supported yet. Tomada was checked with Codex 0.178, 0.179, 0.180; this is 0.177.3.");
    expect(old.sent.some((m) => m.method === "thread/start")).toBe(false);
    for (const version of ["0.178.0", "0.179.4", "0.180.0"]) {
      const checked = fakeCodex(undefined, `codex/${version} (Windows)`);
      await expect(new CodexProvider(() => checked.proc).open({ cwd: "C:/work", mcp: null })).resolves.toBeTruthy();
    }
    expect(codexVersion("tomada/0.181.2 (Windows 10.0.26300; x86_64) xterm")).toBe("0.181.2");
  });

  describe("newer than those Tomada was checked with", () => {
    const locked = LOCKED_FEATURES.map((name) => ({ name, enabled: false }));
    const newer = (userAgent = "codex/0.181.0 (Windows)", features: { name: string; enabled: boolean }[] = locked) => fakeCodex(features, userAgent);
    const open = (codex: ReturnType<typeof fakeCodex>, tried?: string) => new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null, ...(tried ? { tried } : {}) });

    it("turns off what is on and unknown, and refuses when that stays on", async () => {
      const codex = newer(undefined, [...locked, { name: "read_everything", enabled: true }, { name: "unified_exec", enabled: true }, { name: "asleep", enabled: false }]);
      await expect(open(codex, "0.181")).rejects.toThrow("This Codex version isn't supported yet. Tomada couldn't turn off: read_everything.");
      const { config } = codex.sent.find((m) => m.method === "thread/start")!.params as { config: Record<string, unknown> };
      expect(config["features.read_everything"]).toBe(false);
      expect(config).not.toHaveProperty(["features.unified_exec"]);
      expect(config).not.toHaveProperty(["features.asleep"]);
      expect(codex.killed()).toBe(true);
      // One it was checked with keeps what the person's own config has on.
      await expect(open(newer("codex/0.180.0 (Windows)", [...locked, { name: "read_everything", enabled: true }]))).resolves.toBeTruthy();
    });

    it.each(["0.181.0", "0.200.3", "1.0.0"])("asks before anything is sent to %s, and not again after a yes", async (version) => {
      const release = version.split(".").slice(0, 2).join(".");
      const codex = newer(`codex/${version} (Windows)`);
      const session = await open(codex);
      const events: ProviderEvent[] = [];
      void session.send("Cut it", (e) => events.push(e));
      await flush();
      expect(events).toEqual([{ type: "approval.needed", turnId: "", approvalId: "a1", title: `Try Codex ${release}?`, detail: expect.stringContaining("read files outside this film"), tries: release }]);
      // Not even a thread: only what it is.
      expect(codex.sent.map((m) => m.method)).toEqual(["initialize", "initialized"]);
      session.approve("a1", true);
      await flush();
      expect(codex.sent.at(-1)).toMatchObject({ method: "turn/start", params: { input: [{ text: "Cut it" }] } });
      codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
      void session.send("And this", (e) => events.push(e));
      await flush();
      expect(events.filter((e) => e.type === "approval.needed")).toHaveLength(1);

      // Said yes to in an earlier session: not asked. To another release: asked.
      for (const [tried, asks] of [[release, false], ["0.999", true]] as const) {
        const again = newer(`codex/${version} (Windows)`);
        const heard: ProviderEvent[] = [];
        void (await open(again, tried)).send("Cut it", (e) => heard.push(e));
        await flush();
        expect(heard.some((e) => e.type === "approval.needed")).toBe(asks);
      }
    });

    it.each([
      ["the server mail", { "mcpServerStatus/list": { data: [{ name: "mail", runtimeStatus: "ready" }], nextCursor: null } }],
      ["the server mail", { "mcpServerStatus/list": { data: [{ name: "mail", runtimeStatus: null }], nextCursor: null } }],
      ["writing and the network", { "thread/start": { thread: { id: "th-1" }, sandbox: { type: "readOnly", networkAccess: true }, approvalPolicy: "on-request" } }],
      ["writing and the network, acting without asking", { "thread/start": { thread: { id: "th-1" } } }],
      ["acting without asking", { "thread/start": { thread: { id: "th-1" }, sandbox: { type: "readOnly", networkAccess: false }, approvalPolicy: "never" } }],
    ])("is refused when it says that %s stayed on", async (what, more) => {
      const start = (version: string) => fakeCodex(undefined, `codex/${version} (Windows)`, {}, {}, more);
      await expect(open(start("0.181.0"), "0.181")).rejects.toThrow(`Tomada couldn't turn off: ${what}.`);
      await expect(open(start("0.180.0"))).resolves.toBeTruthy();
      // Found out after the yes: said in the turn, and nothing is sent.
      const codex = start("0.181.0");
      const session = await open(codex);
      const events: ProviderEvent[] = [];
      const done = session.send("Cut it", (e) => events.push(e));
      session.approve("a1", true);
      await done;
      expect(events.at(-1)).toMatchObject({ status: "failed", error: expect.stringContaining(what) });
      expect(codex.sent.some((m) => m.method === "turn/start")).toBe(false);
    });

    it("sends nothing after a no or a Stop, and asks again with the next request", async () => {
      const codex = newer();
      const session = await open(codex);
      const events: ProviderEvent[] = [];
      const no = session.send("Cut it", (e) => events.push(e));
      session.approve("a1", false);
      await no;
      expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "", status: "failed", error: "Nothing was sent to Codex 0.181." });
      const stopped = session.send("Cut it", (e) => events.push(e));
      expect(events.at(-1)).toMatchObject({ type: "approval.needed", approvalId: "a2" });
      await session.interrupt();
      await stopped;
      expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "", status: "interrupted" });
      expect(codex.sent.some((m) => m.method === "turn/start")).toBe(false);
      expect(events.some((e) => e.type === "session")).toBe(false);
    });

    it.each([
      ["do something new (holoDeck)", { type: "holoDeck", id: "x" }],
      ["do something new (imageView)", { type: "imageView", id: "x", path: "C:/a.png" }],
      ["use the tools of codex_apps", { type: "mcpToolCall", id: "x", server: "codex_apps", tool: "mail" }],
    ])("is stopped when it starts to %s; a checked one isn't", async (does, item) => {
      for (const [version, stops] of [["0.181.0", true], ["0.180.0", false]] as const) {
        const codex = newer(`codex/${version} (Windows)`);
        const session = await open(codex, "0.181");
        const events: ProviderEvent[] = [];
        const done = session.send("Go", (e) => events.push(e));
        await flush();
        for (const type of ["reasoning", "sleep", "subAgentActivity"]) codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item: { type, id: "ok" } });
        codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item: { type: "mcpToolCall", id: "ok", server: "tomada", tool: "guide" } });
        await flush();
        expect(codex.sent.some((m) => m.method === "turn/interrupt")).toBe(false);
        codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item });
        await flush();
        expect(codex.sent.some((m) => m.method === "turn/interrupt")).toBe(stops);
        codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: stops ? "interrupted" : "completed", error: null } });
        await done;
        expect(events.at(-1)).toEqual(stops ? { type: "turn.done", turnId: "tu-1", status: "failed", error: `Codex tried to ${does}, which Tomada doesn't allow, so the request was stopped.` } : { type: "turn.done", turnId: "tu-1", status: "completed" });
      }
    });
  });

  it("stops what it begins by itself between turns, and the next turn goes on", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    codex.notify("item/started", { threadId: "th-1", turnId: "tu-own", item: { type: "commandExecution", id: "c", command: "dir" } });
    await flush();
    expect(codex.sent.at(-1)).toMatchObject({ method: "turn/interrupt", params: { threadId: "th-1", turnId: "tu-own" } });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    // The next request waits for that one's end, and hears nothing of it.
    codex.notify("item/agentMessage/delta", { threadId: "th-1", turnId: "tu-own", itemId: "m", delta: "Mine" });
    expect(codex.sent.some((m) => m.method === "turn/start")).toBe(false);
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-own", status: "interrupted", error: null } });
    await flush();
    expect(codex.sent.at(-1)).toMatchObject({ method: "turn/start" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await done;
    expect(events.map((e) => e.type)).toEqual(["session", "turn.started", "turn.done"]);
    expect(events.at(-1)).toMatchObject({ status: "completed" });
  });

  it("says that a turn was stopped, not that it crashed, when Codex ends after Stop", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    await session.interrupt();
    codex.close("Codex stopped (exit 1).");
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "interrupted" });
  });

  it("stops a turn of Codex's own beside the running one, and both end", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    void session.send("Go", () => {});
    await flush();
    codex.notify("item/started", { threadId: "th-1", turnId: "tu-own", item: { type: "commandExecution", id: "c", command: "dir" } });
    await flush();
    expect(codex.sent.filter((m) => m.method === "turn/interrupt").map((m) => m.params!.turnId)).toEqual(["tu-own", "tu-1"]);
  });

  it("stops at once while a newer Codex still starts its thread, which the next request takes over", async () => {
    const codex = fakeCodex(undefined, "codex/0.181.0 (Windows)", {}, {}, { "thread/start": undefined });
    let answer = () => {};
    const write = codex.proc.write;
    codex.proc.write = (line) => {
      const m = JSON.parse(line);
      if (m.method !== "thread/start") return write(line);
      codex.sent.push(m);
      answer = () => codex.reply(m.id, { thread: { id: "th-1" }, sandbox: { type: "readOnly", networkAccess: false }, approvalPolicy: "on-request" });
    };
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const first = session.send("One", (e) => events.push(e));
    session.approve("a1", true);
    await flush();
    await session.interrupt();
    await first;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "", status: "interrupted" });
    void session.send("Two", (e) => events.push(e));
    await flush();
    answer();
    await flush();
    expect(codex.sent.filter((m) => m.method === "thread/start")).toHaveLength(1);
    expect(codex.sent.filter((m) => m.method === "turn/start").map((m) => (m.params!.input as { text: string }[])[0]!.text)).toEqual(["Two"]);
  });

  it("says what broke the rules however the turn ends, and starts the next one without it", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    codex.notify("item/started", { threadId: "th-child", turnId: "tu-child", item: { type: "webSearch", id: "w" } });
    expect(session.dead).toBeNull();
    codex.close("Codex stopped (exit 1).");
    expect(session.dead).toBe("Codex stopped (exit 1).");
    await done;
    expect(events.at(-1)).toMatchObject({ status: "failed", error: "Codex tried to search the web, which Tomada doesn't allow, so the request was stopped." });
    void session.send("Again", (e) => events.push(e));
    codex.ask(5, "item/fileChange/requestApproval", { threadId: "th-1", turnId: "tu-2" });
    expect(events.at(-1)).toMatchObject({ type: "approval.needed" });
  });

  it("stops a turn whose sub-agent runs a command, and the sub-agent with it", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    codex.notify("item/started", { threadId: "th-child", turnId: "tu-child", item: { type: "agentMessage", id: "m" } });
    codex.notify("item/started", { threadId: "th-child", turnId: "tu-child", item: { type: "commandExecution", id: "c", command: "dir" } });
    await flush();
    expect(codex.sent.filter((m) => m.method === "turn/interrupt").map((m) => m.params)).toEqual([{ threadId: "th-child", turnId: "tu-child" }, { threadId: "th-1", turnId: "tu-1" }]);
    codex.notify("turn/completed", { threadId: "th-child", turn: { id: "tu-child", status: "interrupted", error: null } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
    expect(events.at(-1)).toMatchObject({ status: "failed", error: "Codex tried to run a command, which Tomada doesn't allow, so the request was stopped." });
  });

  it.each([
    ["run a command", { type: "commandExecution", id: "c1", command: "type C:\\Windows\\win.ini", status: "inProgress" }],
    ["search the web", { type: "webSearch", id: "c1", query: "a film's words" }],
  ])("stops a turn in which Codex starts to %s anyway, and fails it", async (does, item) => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Read win.ini", (e) => events.push(e));
    await flush();
    codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item });
    await flush();
    expect(codex.sent.find((m) => m.method === "turn/interrupt")!.params).toEqual({ threadId: "th-1", turnId: "tu-1" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "failed", error: `Codex tried to ${does}, which Tomada doesn't allow, so the request was stopped.` });
  });

  it("declines every command without asking the user, after the tripwire too", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Look around", (e) => events.push(e));
    await flush();
    codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item: { type: "commandExecution", id: "c1", command: "dir C:\\Windows", status: "inProgress" } });
    codex.ask(90, "item/commandExecution/requestApproval", { threadId: "th-1", turnId: "tu-1", itemId: "c1", command: "dir C:\\Windows" });
    await flush();
    expect(events.some((e) => e.type === "approval.needed")).toBe(false);
    expect(codex.sent.find((m) => m.id === 90)).toEqual({ id: 90, result: { decision: "decline" } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await done;
  });

  it("says only that Codex rejected its sign-in, never the config its error names", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("hi", (e) => events.push(e));
    await flush();
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "failed", error: { message: "Missing environment variable: `FLEET_PROXY_KEY`." } } });
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "failed", error: "Codex rejected its sign-in. Check that the codex CLI works in a terminal, and your Codex provider or key settings.", rejected: "key" });
  });

  it("says a login can fix it only when Codex's provider runs on its login, not a key variable (founder's setup)", async () => {
    const ended = async (config: Record<string, unknown>, message: string, more: object = {}) => {
      const codex = fakeCodex(undefined, undefined, config);
      const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", model: "gpt-5.5", mcp: null });
      const events: ProviderEvent[] = [];
      const done = session.send("hi", (e) => events.push(e));
      await flush();
      codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "failed", error: { message, ...more } } });
      await done;
      return events.at(-1) as { error?: string; rejected?: string };
    };
    const proxy = { model_provider: "proxy", model_providers: { proxy: { env_key: "SOME_KEY" }, other: {} } };
    const bare = "unexpected status 401 Unauthorized";
    expect(await ended({}, bare)).toMatchObject({ error: "Codex isn't signed in. Sign in, then send again.", rejected: "signIn" });
    expect((await ended({ ...proxy, model_provider: "other" }, bare)).rejected).toBe("signIn"); // another provider's key
    expect((await ended(proxy, bare)).rejected).toBe("key");
    expect((await ended({}, "Not logged in")).rejected).toBe("signIn");
    expect((await ended({}, "Incorrect API key provided")).rejected).toBe("key");
    expect((await ended(proxy, "The model is overloaded")).rejected).toBeUndefined();
    // A listed model the gateway doesn't serve (this PC's GPT-5.5), in its words and by Codex's own code.
    const gone = { error: "The model GPT 5.5 isn't available to Codex here. Choose another model, then send again.", rejected: "model" };
    expect(await ended(proxy, "unknown provider for model gpt-5.5")).toMatchObject(gone);
    expect(await ended(proxy, "Something else.", { codexErrorInfo: "modelNotFound" })).toMatchObject(gone);
  });

  it("keeps a Stop that comes before Codex has given the turn an id, and sends it once it has", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await session.interrupt();
    expect(codex.sent.some((m) => m.method === "turn/interrupt")).toBe(false);
    await flush();
    expect(codex.sent.filter((m) => m.method === "turn/interrupt").map((m) => m.params)).toEqual([{ threadId: "th-1", turnId: "tu-1" }]);
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "interrupted" });
  });

  it("declines a file change or MCP question that comes after Stop, without asking", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    await session.interrupt();
    codex.ask(92, "item/fileChange/requestApproval", { threadId: "th-1", turnId: "tu-1", itemId: "f2", reason: "write notes.txt" });
    codex.ask(93, "mcpServer/elicitation/request", { threadId: "th-1", turnId: "tu-1", serverName: "tomada", message: "Continue?" });
    await flush();
    expect(events.some((e) => e.type === "approval.needed")).toBe(false);
    expect(codex.sent.find((m) => m.id === 92)).toEqual({ id: 92, result: { decision: "decline" } });
    expect(codex.sent.find((m) => m.id === 93)).toEqual({ id: 93, result: { action: "decline", content: null, _meta: null } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
  });

  it("interrupts a turn, declining what waits, and ends it as Codex reports", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    codex.ask(91, "item/fileChange/requestApproval", { threadId: "th-1", turnId: "tu-1", itemId: "f1", reason: "write notes.txt" });
    await flush();
    await session.interrupt();
    expect(codex.sent.find((m) => m.id === 91)).toEqual({ id: 91, result: { decision: "decline" } });
    expect(codex.sent.find((m) => m.method === "turn/interrupt")!.params).toEqual({ threadId: "th-1", turnId: "tu-1" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "interrupted", error: null } });
    await done;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "interrupted" });
  });

  it("fails a turn when app-server goes away, and resumes a thread by id", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", resume: "th-old", mcp: { url: "http://127.0.0.1:7000/mcp" } });
    expect(codex.sent[3]).toMatchObject({ method: "thread/resume", params: { threadId: "th-old", config: { "mcp_servers.tomada": { url: "http://127.0.0.1:7000/mcp", default_tools_approval_mode: "approve", tool_timeout_sec: 14_460 } } } });
    const events: ProviderEvent[] = [];
    const done = session.send("Go", (e) => events.push(e));
    await flush();
    codex.close("codex app-server exited.");
    await done;
    expect(events[0]).toEqual({ type: "session", sessionId: "th-old" });
    expect(events.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: "codex app-server exited." });
    session.close();
    expect(codex.killed()).toBe(true);
  });
});

describe("Codex's models", () => {
  const row = (model: string, more: object = {}) => ({ model, displayName: model.toUpperCase(), hidden: false, isDefault: false, supportedReasoningEfforts: ["low", "max"].map((reasoningEffort) => ({ reasoningEffort })), defaultReasoningEffort: "low", ...more });

  it("follows every page, leaves out hidden models, and takes the default from the user's config", async () => {
    const codex = fakeCodex(undefined, undefined, { model: "gpt-b", model_reasoning_effort: "max" }, {
      "": { data: [row("gpt-a", { isDefault: true }), row("secret", { hidden: true })], nextCursor: "p2" },
      p2: { data: [row("gpt-b")], nextCursor: null },
    });
    expect(await new CodexProvider(() => codex.proc).models("C:/work", new AbortController().signal)).toEqual([
      { model: "gpt-a", name: "GPT-A", efforts: ["low", "max"], defaultEffort: "low" },
      { model: "gpt-b", name: "GPT-B", efforts: ["low", "max"], defaultEffort: "max", isDefault: true },
    ]);
    expect(codex.sent.filter((m) => m.method === "model/list").map((m) => m.params)).toEqual([{ cursor: null, includeHidden: false }, { cursor: "p2", includeHidden: false }]);
    expect(codex.sent.some((m) => m.method === "thread/start")).toBe(false);
    expect(codex.killed()).toBe(true);
  });

  it("says of each model that it runs on something of the user's own, also a local one without a key", async () => {
    const own = async (config: Record<string, unknown>) => (await new CodexProvider(() => fakeCodex(undefined, undefined, config, { "": { data: [row("gpt-a")], nextCursor: null } }).proc).models("C:/work", new AbortController().signal)).every((m) => m.ownKey);
    expect(await own({ model_provider: "local", model_providers: { local: {} } })).toBe(true);
    expect(await own({ model_provider: "openai" })).toBe(false);
    expect(await own({})).toBe(false);
  });

  it("stops at a page that comes round again, and refuses a version it wasn't checked with", async () => {
    const loop = fakeCodex(undefined, undefined, {}, { "": { data: [row("gpt-a", { isDefault: true })], nextCursor: "p2" }, p2: { data: [], nextCursor: "p2" } });
    expect(await new CodexProvider(() => loop.proc).models("C:/work", new AbortController().signal)).toHaveLength(1);
    const old = fakeCodex(undefined, "codex/0.99.0 (Windows)");
    await expect(new CodexProvider(() => old.proc).models("C:/work", new AbortController().signal)).rejects.toThrow("isn't supported yet");
    expect(old.killed()).toBe(true);
  });

  it("keeps a configured model the list doesn't have as Codex's default, named by its own id", () => {
    expect(codexModels([row("gpt-a", { isDefault: true })], { model: "house-model" })[0]).toEqual({ model: null, name: "Codex default", detail: "house-model", efforts: [], isDefault: true });
    expect(codexModels([row("gpt-a", { isDefault: true })], {})).toEqual([{ model: "gpt-a", name: "GPT-A", efforts: ["low", "max"], defaultEffort: "low", isDefault: true }]);
  });
});
