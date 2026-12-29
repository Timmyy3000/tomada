import { describe, expect, it } from "vitest";
import { asking, bare, codexModels, CodexProvider, type CodexProcess } from "../codex";
import type { ProviderEvent } from "../events";

/** A scripted `codex app-server`: answers the session's setup, and lets the test send what Codex would. */
function fakeCodex(config: Record<string, unknown> = {}, pages: Record<string, unknown> = {}, more: Record<string, unknown> = {}) {
  const sent: { id?: number; method?: string; params?: Record<string, unknown>; result?: unknown }[] = [];
  let onLine: (l: string) => void = () => {};
  let onClose: (r: string) => void = () => {};
  let killed = false;
  const results: Record<string, unknown> = {
    initialize: { userAgent: "codex/0.180.0 (Windows 10.0.26300; x86_64)", codexHome: "/h", platformFamily: "windows", platformOs: "windows" },
    "config/read": { config: { mcp_servers: { node_repl: { command: "node" }, pencil: { url: "http://x" } }, ...config }, origins: {} },
    "thread/start": { thread: { id: "th-1" } },
    "thread/resume": { thread: { id: "th-old" } },
    "turn/start": { turn: { id: "tu-1" } },
    "turn/interrupt": {},
    "thread/backgroundTerminals/clean": {},
    "thread/backgroundTerminals/terminate": {},
    "thread/backgroundTerminals/list": { data: [] },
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
    fail: (id: number) => onLine(JSON.stringify({ id, error: { code: -32601, message: "unknown method" } })),
    ask: (id: number, method: string, params: unknown) => onLine(JSON.stringify({ id, method, params })),
    close: (reason: string) => onClose(reason),
  };
}

const flush = async () => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};

describe("Codex through codex app-server", () => {
  it("says which model answered, as Codex named it for the thread", async () => {
    const codex = fakeCodex({}, {}, { "thread/start": { thread: { id: "th-1" }, model: "gpt-5.5" } });
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const sent = session.send("hi", (e) => void events.push(e));
    await flush();
    codex.notify("model/rerouted", { threadId: "th-1", turnId: "tu-1", fromModel: "gpt-5.5", toModel: "gpt-5.5-mini" });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await sent;
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "tu-1", status: "completed", models: ["gpt-5.5", "gpt-5.5-mini"] });
  });

  it("starts a thread with all the user has and Tomada's MCP beside it, and maps a turn to the event stream", async () => {
    const codex = fakeCodex({ developer_instructions: "Speak Dutch." });
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", model: "gpt-5.5", mcp: { command: "tomada-mcp", args: ["--root", "C:/work"] } });
    expect(codex.sent.map((m) => m.method)).toEqual(["initialize", "initialized", "config/read", "thread/start"]);
    const { config, developerInstructions, ...thread } = codex.sent[3]!.params as { config: Record<string, unknown>; developerInstructions: string };
    expect(thread).toEqual({ cwd: "C:/work", approvalPolicy: "on-request", sandbox: "workspace-write", model: "gpt-5.5" });
    expect(developerInstructions).toMatch(/^Speak Dutch\.\n\nYou are the agent in the chat of Tomada/);
    expect(developerInstructions).toContain("don't promise to say when it is done");
    // Nothing of theirs is turned off, and the folder isn't trusted until they said so: by the table, as Codex passes over the dotted name.
    expect(config).toEqual({
      projects: { "C:/work": { trust_level: "untrusted" } },
      "mcp_servers.tomada": { command: "tomada-mcp", args: ["--root", "C:/work"], enabled: true, default_tools_approval_mode: "approve", tool_timeout_sec: 14_460 },
    });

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

  it("asks as Codex does by default, never with full access, and before every command where its sandbox on Windows leaks", async () => {
    const ask = { approvalPolicy: "on-request", sandbox: "workspace-write" };
    expect(asking("full", { windows: { sandbox: "unelevated" } }, true)).toEqual({ approvalPolicy: "never", sandbox: "danger-full-access" });
    expect(asking("ask", { windows: { sandbox: "unelevated" } }, true)).toEqual({ ...ask, approvalPolicy: "untrusted" });
    expect(asking("ask", { windows: { sandbox: "elevated" } }, true)).toEqual(ask);
    expect(asking("ask", {}, true)).toEqual(ask);
    expect(asking("ask", { windows: { sandbox: "unelevated" } }, false)).toEqual(ask);
    const codex = fakeCodex();
    await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null, access: "full", folder: true });
    expect(codex.sent[3]!.params).toMatchObject({ approvalPolicy: "never", sandbox: "danger-full-access", config: { projects: { "C:/work": { trust_level: "trusted" } } } });
  });

  it.each([
    ["a command", "item/commandExecution/requestApproval", { command: "curl x.org", reason: "To fetch it.", proposedExecpolicyAmendment: ["curl"] }, { title: "Run a command", says: { by: "Codex", words: "To fetch it." }, detail: "curl x.org", more: { for: "always", what: "commands that begin with curl" } }, [{ decision: "accept" }, { decision: { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["curl"] } } }, { decision: "decline" }]],
    ["a command it has no rule for", "item/commandExecution/requestApproval", { command: "x" }, { title: "Run a command", more: { for: "chat", what: "this command" } }, [{ decision: "accept" }, { decision: "acceptForSession" }, { decision: "decline" }]],
    ["a command that is all of its rule, which is still a beginning", "item/commandExecution/requestApproval", { command: "/bin/bash -lc 'git push'", proposedExecpolicyAmendment: ["git", "push"] }, { title: "Run a command", detail: "git push", more: { for: "always", what: "commands that begin with git push" } }, [{ decision: "accept" }, { decision: { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["git", "push"] } } }, { decision: "decline" }]],
    ["a script whose rule has the shell too", "item/commandExecution/requestApproval", { command: "/bin/bash -lc 'ls > a'", proposedExecpolicyAmendment: ["/bin/bash", "-lc", "ls > a"] }, { title: "Run a command", detail: "ls > a", more: { for: "always", what: "this command" } }, [{ decision: "accept" }, { decision: { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["/bin/bash", "-lc", "ls > a"] } } }, { decision: "decline" }]],
    ["a long command, whole as its rule", "item/commandExecution/requestApproval", { command: `/bin/bash -lc 'curl ${"x".repeat(90)}'`, proposedExecpolicyAmendment: ["/bin/bash", "-lc", `curl ${"x".repeat(90)}`] }, { title: "Run a command", detail: `curl ${"x".repeat(90)}` }, [{ decision: "accept" }, { decision: { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["/bin/bash", "-lc", `curl ${"x".repeat(90)}`] } } }, { decision: "decline" }]],
    ["a long command by its beginning", "item/commandExecution/requestApproval", { command: `curl ${"x".repeat(90)}`, proposedExecpolicyAmendment: ["curl"] }, { title: "Run a command", more: { for: "always", what: "commands that begin with curl" } }, [{ decision: "accept" }, { decision: { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["curl"] } } }, { decision: "decline" }]],
    ["a website", "item/commandExecution/requestApproval", { networkApprovalContext: { host: "x.org", protocol: "https" }, proposedNetworkPolicyAmendments: [{ host: "x.org", action: "deny" }, { host: "x.org", action: "allow" }] }, { title: "Open x.org", more: { for: "always", what: "pages on x.org" } }, [{ decision: "accept" }, { decision: { applyNetworkPolicyAmendment: { network_policy_amendment: { host: "x.org", action: "allow" } } } }, { decision: "decline" }]],
    ["a file outside", "item/fileChange/requestApproval", { grantRoot: "C:/other" }, { title: "Write outside this project", detail: "C:/other", more: { for: "chat", what: "everything in C:/other" } }, [{ decision: "accept" }, { decision: "acceptForSession" }, { decision: "decline" }]],
    ["more than the project", "item/permissions/requestApproval", { permissions: { network: { enabled: true } }, reason: "Because." }, { title: "Go beyond this project" }, [{ permissions: { network: { enabled: true } }, scope: "turn" }, { permissions: { network: { enabled: true } }, scope: "session" }, { permissions: {}, scope: "turn" }]],
    ["another server's tool", "mcpServer/elicitation/request", { serverName: "mail", message: "Allow it?", _meta: { codex_approval_kind: "mcp_tool_call", persist: ["session", "always"], tool_name: "send" } }, { title: "Use send of mail", detail: "Allow it?", more: { for: "always", what: "send of mail" } }, [{ action: "accept", content: {}, _meta: null }, { action: "accept", content: {}, _meta: { persist: "always" } }, { action: "decline", content: null, _meta: null }]],
    ["what a server asks itself", "mcpServer/elicitation/request", { serverName: "mail", message: "Continue?" }, { title: "mail asks to continue", detail: "Continue?" }, [{ action: "accept", content: {}, _meta: null }, { action: "accept", content: {}, _meta: null }, { action: "decline", content: null, _meta: null }]],
  ] as const)("asks before %s, and gives Codex each answer in its own words", async (_what, method, params, shown, replies) => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    void session.send("Go", (e) => events.push(e));
    await flush();
    for (const [i, reply] of (["once", "always", "no"] as const).entries()) {
      codex.ask(80 + i, method, { threadId: "th-1", turnId: "tu-1", ...params });
      const asked = events.at(-1) as Extract<ProviderEvent, { type: "approval.needed" }>;
      expect(asked).toMatchObject({ type: "approval.needed", turnId: "tu-1", ...shown });
      expect("more" in asked).toBe("more" in shown || method === "item/permissions/requestApproval");
      session.approve(asked.approvalId, reply);
      await flush();
      expect(codex.sent.find((m) => m.id === 80 + i)).toEqual({ id: 80 + i, result: replies[i] });
    }
  });

  it("shows a command without the shell around it, but only where that is the very same", () => {
    for (const [whole, inner] of [
      [`/bin/bash -lc 'curl -sS x.org'`, "curl -sS x.org"],
      ["/bin/bash -lc ls", "ls"],
      [`/usr/bin/zsh -lc "echo it's"`, "echo it's"],
      [String.raw`"C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command 'Set-Content a.txt x'`, "Set-Content a.txt x"],
      [String.raw`"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -Command "Get-Item a"`, "Get-Item a"],
    ] as const) expect(bare(whole)).toBe(inner);
    // A shell from anywhere else is part of what is asked about: the model can name one that it has put there itself.
    for (const other of ["./x/sh -c ls", "/root/film/media/bash -lc 'ls -la'", String.raw`"C:\film\media\pwsh.exe" -Command 'Get-ChildItem'`, "media/powershell -Command dir", "bash -lc ls", "sh -c ls", "pwsh -Command dir", "powershell.exe -Command dir", "/bin/../film/bash -lc ls", "/film/bin/bash -lc ls", "/usr/local/bin/bash -lc ls", String.raw`"C:\Program Files\PowerShell\..\film\pwsh.exe" -Command 'dir'`, String.raw`"C:\Program Files\PowerShell\7\x\pwsh.exe" -Command 'dir'`, String.raw`"D:\Program Files\PowerShell\7\pwsh.exe" -Command 'dir'`, String.raw`"C:\film\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -Command 'dir'`]) expect(bare(other)).toBe(other);
    for (const same of [`/bin/bash -lc 'a' 'b'`, `/bin/bash -lc 'a'\\''b'`, '/bin/bash -lc "echo $HOME"', "/bin/bash -lc 'a'; rm b", "curl x.org", "/tmp/evil -c 'ls'", "bash script.sh"]) expect(bare(same)).toBe(same);
  });

  it("shows its commands, searches and helpers as steps, one the user didn't allow too", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    void session.send("Go", (e) => events.push(e));
    await flush();
    const on = { threadId: "th-1", turnId: "tu-1" };
    for (const [type, item] of [["started", { type: "commandExecution", id: "c", command: "dir" }], ["completed", { type: "commandExecution", id: "c", command: "dir", status: "declined" }], ["started", { type: "commandExecution", id: "e", command: "ls" }], ["completed", { type: "commandExecution", id: "e", command: "ls", status: "completed", exitCode: 0, aggregatedOutput: "a.txt\n" }], ["started", { type: "webSearch", id: "w", query: "boats" }], ["completed", { type: "webSearch", id: "w", query: "boats", action: { type: "openPage", url: "https://x.org" } }], ["started", { type: "collabAgentToolCall", id: "h", tool: "spawnAgent", prompt: "Look" }], ["started", { type: "collabAgentToolCall", id: "h2", tool: "wait" }]] as const) codex.notify(`item/${type}`, { ...on, item });
    expect(events.slice(2)).toEqual([
      { type: "tool.started", turnId: "tu-1", toolId: "c", name: "shell", input: "dir" },
      { type: "tool.finished", turnId: "tu-1", toolId: "c", ok: false, why: "declined" },
      { type: "tool.started", turnId: "tu-1", toolId: "e", name: "shell", input: "ls" },
      { type: "tool.finished", turnId: "tu-1", toolId: "e", ok: true, output: "a.txt" },
      { type: "tool.started", turnId: "tu-1", toolId: "w", name: "web search", input: "boats" },
      { type: "tool.finished", turnId: "tu-1", toolId: "w", ok: true, input: "https://x.org" },
      { type: "tool.started", turnId: "tu-1", toolId: "h", name: "helper", input: "Look" },
    ]);
  });

  it("ends its running commands on Stop, a helper's too, which Codex leaves running, or else the whole program", async () => {
    for (const cleans of [true, false]) {
      const codex = fakeCodex();
      const write = codex.proc.write;
      codex.proc.write = (line) => {
        const m = JSON.parse(line);
        if (cleans || m.method !== "thread/backgroundTerminals/clean") return write(line);
        codex.fail(m.id);
      };
      const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
      void session.send("Go", () => {});
      await flush();
      codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item: { type: "commandExecution", id: "c", command: "ping" } });
      codex.notify("turn/started", { threadId: "th-child", turn: { id: "tu-child" } });
      codex.notify("item/started", { threadId: "th-child", turnId: "tu-child", item: { type: "commandExecution", id: "c2", command: "ping" } });
      await session.interrupt();
      await flush();
      expect(codex.sent.filter((m) => m.method === "turn/interrupt").map((m) => m.params)).toEqual([{ threadId: "th-1", turnId: "tu-1" }, { threadId: "th-child", turnId: "tu-child" }]);
      if (cleans) expect(codex.sent.filter((m) => m.method === "thread/backgroundTerminals/clean").map((m) => m.params)).toEqual([{ threadId: "th-1" }, { threadId: "th-child" }]);
      expect(codex.killed()).toBe(!cleans);
    }
  });

  it("shows a turn it begins by itself, and what it left running, which can be ended", async () => {
    let left = [{ processId: "7", command: "npm run dev" }];
    const codex = fakeCodex();
    const write = codex.proc.write;
    codex.proc.write = (line) => {
      const m = JSON.parse(line);
      if (m.method !== "thread/backgroundTerminals/list") return write(line);
      codex.sent.push(m);
      codex.reply(m.id, { data: left });
    };
    const own: ProviderEvent[] = [];
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null }, (e) => own.push(e));
    void session.send("Go", () => {});
    await flush();
    codex.notify("item/started", { threadId: "th-1", turnId: "tu-1", item: { type: "commandExecution", id: "c", command: "npm run dev" } });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-1", status: "completed", error: null } });
    await flush();
    expect(own).toEqual([{ type: "background", tasks: [{ id: "7", what: "npm run dev" }] }]);
    left = [];
    session.end("7");
    await flush();
    expect(codex.sent.find((m) => m.method === "thread/backgroundTerminals/terminate")!.params).toEqual({ threadId: "th-1", processId: "7" });
    expect(own.at(-1)).toEqual({ type: "background", tasks: [] });
    own.length = 0;
    codex.notify("turn/started", { threadId: "th-1", turn: { id: "tu-own" } });
    codex.notify("item/agentMessage/delta", { threadId: "th-1", turnId: "tu-own", itemId: "m", delta: "Going on." });
    codex.notify("turn/completed", { threadId: "th-1", turn: { id: "tu-own", status: "completed", error: null } });
    expect(own).toEqual([{ type: "turn.started", turnId: "tu-own", own: true }, { type: "text.delta", turnId: "tu-own", text: "Going on." }, { type: "turn.done", turnId: "tu-own", status: "completed" }]);
  });

  it("sets up its own sandbox on Windows when told to, and says whether that is needed", async () => {
    const signal = new AbortController().signal;
    const on = (config: Record<string, unknown>, windows = true) => {
      const codex = fakeCodex(config, {}, { "windowsSandbox/setupStart": { started: true } });
      return { codex, provider: new CodexProvider(() => codex.proc, () => true, windows) };
    };
    expect(await on({}, false).provider.sandbox("C:/work", true, signal)).toBe("none");
    expect(await on({ windows: { sandbox: "elevated" } }).provider.sandbox("C:/work", false, signal)).toBe("ready");
    // The other one leaks: it is still needed.
    for (const config of [{}, { windows: { sandbox: "unelevated" } }]) expect(await on(config).provider.sandbox("C:/work", false, signal)).toBe("needed");
    for (const [answer, ends] of [[{ success: true, error: null }, "ready"], [{ success: false, error: "You said no." }, "You said no."]] as const) {
      const { codex, provider } = on({});
      const setting = provider.sandbox("C:/work", true, signal).catch((e: Error) => e.message);
      await flush();
      expect(codex.sent.at(-1)).toMatchObject({ method: "windowsSandbox/setupStart", params: { mode: "elevated", cwd: "C:/work" } });
      codex.notify("windowsSandbox/setupCompleted", { mode: "elevated", ...answer });
      expect(await setting).toBe(ends);
      expect(codex.killed()).toBe(true);
    }
  });

  it("asks the user its questions, and gives no answer to one they leave", async () => {
    const codex = fakeCodex();
    const session = await new CodexProvider(() => codex.proc).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    void session.send("Go", (e) => events.push(e));
    await flush();
    for (const [id, reply] of [[70, true], [71, false]] as const) {
      codex.ask(id, "item/tool/requestUserInput", { threadId: "th-1", turnId: "tu-1", questions: [{ id: "q1", header: "Colour", question: "Which?", isSecret: true, options: [{ label: "Red", description: "Warm" }] }] });
      const asked = events.at(-1) as Extract<ProviderEvent, { type: "question.needed" }>;
      expect(asked).toMatchObject({ type: "question.needed", questions: [{ id: "q1", header: "Colour", question: "Which?", secret: true, options: [{ label: "Red", description: "Warm" }] }] });
      if (reply) session.answer(asked.approvalId, { q1: ["Red"] });
      else session.approve(asked.approvalId, "no");
      await flush();
      expect(codex.sent.find((m) => m.id === id)).toEqual({ id, result: { answers: reply ? { q1: { answers: ["Red"] } } : {} } });
    }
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
      const codex = fakeCodex(config);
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
    const codex = fakeCodex({ model: "gpt-b", model_reasoning_effort: "max" }, {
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
    const own = async (config: Record<string, unknown>) => (await new CodexProvider(() => fakeCodex(config, { "": { data: [row("gpt-a")], nextCursor: null } }).proc).models("C:/work", new AbortController().signal)).every((m) => m.ownKey);
    expect(await own({ model_provider: "local", model_providers: { local: {} } })).toBe(true);
    expect(await own({ model_provider: "openai" })).toBe(false);
    expect(await own({})).toBe(false);
  });

  it("stops at a page that comes round again", async () => {
    const loop = fakeCodex({}, { "": { data: [row("gpt-a", { isDefault: true })], nextCursor: "p2" }, p2: { data: [], nextCursor: "p2" } });
    expect(await new CodexProvider(() => loop.proc).models("C:/work", new AbortController().signal)).toHaveLength(1);
  });

  it("keeps a configured model the list doesn't have as Codex's default, named by its own id", () => {
    expect(codexModels([row("gpt-a", { isDefault: true })], { model: "house-model" })[0]).toEqual({ model: null, name: "Codex default", detail: "house-model", efforts: [], isDefault: true });
    expect(codexModels([row("gpt-a", { isDefault: true })], {})).toEqual([{ model: "gpt-a", name: "GPT-A", efforts: ["low", "max"], defaultEffort: "low", isDefault: true }]);
  });
});
