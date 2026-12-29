import { landedRevision } from "../events";
import type { ModelInfo, Options, PermissionResult, PermissionUpdate, Query, SDKMessage, SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";
import { describe, expect, it, vi } from "vitest";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { alwaysOf, claudeEnv, claudeModels, ClaudeProvider, questionOf, splitToolName, type QueryFn } from "../claude";
import type { ProviderEvent } from "../events";

/**
 * A scripted query: for each user message, `turn` yields the SDK messages Claude would. It can call the permission
 * callback the session gave, as Claude does before a tool that isn't allowed.
 */
function fakeQuery(turn: (text: string, options: Options) => AsyncGenerator<SDKMessage>) {
  const seen: { options?: Options; flags?: unknown; prompts: string[]; interrupted: number } = { prompts: [], interrupted: 0 };
  const run: QueryFn = ({ prompt, options }) => {
    seen.options = options;
    async function* messages(): AsyncGenerator<SDKMessage, void> {
      yield { type: "system", subtype: "init", session_id: "s-1" } as SDKMessage;
      for await (const m of prompt as AsyncIterable<SDKUserMessage>) {
        const text = m.message.content as string;
        seen.prompts.push(text);
        yield* turn(text, options);
      }
    }
    const q = messages() as Query;
    q.applyFlagSettings = async (flags) => void (seen.flags = flags);
    q.interrupt = async () => {
      seen.interrupted++;
      return undefined;
    };
    return q;
  };
  return { run, seen };
}

const text = (t: string) => ({ type: "stream_event", parent_tool_use_id: null, event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: t } } }) as unknown as SDKMessage;
const toolUse = (id: string, name: string, input: unknown) => ({ type: "assistant", parent_tool_use_id: null, message: { content: [{ type: "tool_use", id, name, input }] } }) as unknown as SDKMessage;
const toolResult = (id: string, content: string, isError = false) => ({ type: "user", parent_tool_use_id: null, message: { role: "user", content: [{ type: "tool_result", tool_use_id: id, content, is_error: isError }] } }) as unknown as SDKMessage;
const result = (subtype = "success") => ({ type: "result", subtype, ...(subtype === "success" ? {} : { errors: ["It stopped."] }) }) as unknown as SDKMessage;

describe("Claude through the Agent SDK", () => {
  it("runs the installed Claude with all the user has, Tomada's MCP beside it, and nothing the folder brings", async () => {
    const { run, seen } = fakeQuery(async function* () {
      yield result();
    });
    const session = await new ClaudeProvider(run, "C:/Users/me/.local/bin/claude.exe", () => ({ PATH: "C:/bin", ANTHROPIC_BASE_URL: "https://gw.example" })).open({ cwd: "C:/work", model: "opus", effort: "high", resume: "s-0", mcp: { command: "tomada-mcp", args: ["--root", "C:/work"] } });
    await session.send("hi", () => {});
    expect(seen.options).toMatchObject({
      cwd: "C:/work",
      model: "opus",
      effort: "high",
      resume: "s-0",
      pathToClaudeCodeExecutable: "C:/Users/me/.local/bin/claude.exe",
      includePartialMessages: true,
      permissionMode: "acceptEdits",
      allowedTools: ["mcp__tomada"],
      settingSources: ["user"],
      env: { PATH: "C:/bin", ANTHROPIC_BASE_URL: "https://gw.example" },
      mcpServers: { tomada: { type: "stdio", command: "tomada-mcp", args: ["--root", "C:/work"], timeout: 14_460_000 } },
    });
    for (const limit of ["tools", "strictMcpConfig", "allowDangerouslySkipPermissions", "settings"]) expect(seen.options).not.toHaveProperty(limit);
    expect(seen.options!.canUseTool).toBeTypeOf("function");
  });

  it("never asks with full access, uses the folder's own settings after a yes, and gives Claude its rules back", async () => {
    const { run, seen } = fakeQuery(async function* () {
      yield result();
    });
    const open = (more: object) => new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null, ...more });
    await open({ access: "full", folder: true });
    expect(seen.options).toMatchObject({ permissionMode: "bypassPermissions", allowDangerouslySkipPermissions: true, settingSources: ["user", "project", "local"] });
    await open({ rules: ["Bash(git status)"] });
    expect(seen.options).toMatchObject({ permissionMode: "acceptEdits", settingSources: ["user"] });
    expect(seen.flags).toEqual({ permissions: { allow: ["Bash(git status)"] } });
    // Never on its command line, where others on the computer can read them.
    expect(seen.options).not.toHaveProperty("settings");
  });

  it("says what it asks about in the chat's words", () => {
    const ask = (tool: string, input: Record<string, unknown>) => questionOf(tool, input, "/films/sea", "Do it");
    expect(ask("Bash", { command: "curl x.org", description: "Harmless" })).toEqual({ title: "Run a command", says: { by: "Claude", words: "Harmless" }, detail: "curl x.org" });
    expect(ask("Bash", { command: "ls", description: " " })).toEqual({ title: "Run a command", detail: "ls" });
    expect(ask("WebFetch", { url: "https://x.org/a?b=1", prompt: "p" })).toEqual({ title: "Open x.org", detail: "https://x.org/a?b=1" });
    expect(ask("WebFetch", { url: "nowhere" })).toEqual({ title: "Open a page", detail: "nowhere" });
    expect(ask("Write", { file_path: "/films/other/a.txt", content: "x" })).toEqual({ title: "Write outside this project", detail: "/films/other/a.txt" });
    expect(ask("Edit", { file_path: "/films/sea/.claude/settings.json" })).toEqual({ title: "Change a protected file", detail: "/films/sea/.claude/settings.json" });
    expect(ask("Read", { file_path: "../secret" })).toEqual({ title: "Read outside this project", detail: "../secret" });
    expect(ask("mcp__mail__send", { to: "a" })).toEqual({ title: "Use send of mail", detail: '{\n "to": "a"\n}' });
    expect(ask("CronCreate", {})).toEqual({ title: "Do it" });
    // However long: what is left out is what nobody was asked about.
    expect(ask("Bash", { command: "x".repeat(9000) }).detail).toHaveLength(9000);
  });

  it("makes an 'always' of what Claude suggests: for this session, and its rules to be kept, but never another mode", async () => {
    const suggestions = [
      { type: "addRules", behavior: "allow", destination: "localSettings", rules: [{ toolName: "Bash", ruleContent: "echo (a\\b)" }, { toolName: "WebSearch" }] },
      { type: "addRules", behavior: "deny", destination: "localSettings", rules: [{ toolName: "Read" }] },
      { type: "addDirectories", directories: ["/other"], destination: "session" },
      { type: "setMode", mode: "bypassPermissions", destination: "session" },
    ] as PermissionUpdate[];
    const always = alwaysOf(suggestions)!;
    expect(always.rules).toEqual(["Bash(echo \\(a\\\\b\\))", "WebSearch"]);
    expect(always.updates.map((u) => [u.type, u.destination])).toEqual([["addRules", "session"], ["addDirectories", "session"]]);
    // Said in words, as it can be more than what is asked about.
    const what = (...rules: { toolName: string; ruleContent?: string }[]) => alwaysOf([{ type: "addRules", behavior: "allow", destination: "localSettings", rules }], "curl x.org")!.what;
    expect(what({ toolName: "Bash", ruleContent: "curl x.org" })).toBe("this command");
    expect(what({ toolName: "Bash", ruleContent: "curl:*" })).toBe("commands that begin with curl");
    expect(what({ toolName: "Bash", ruleContent: "npm run *" })).toBe("commands that begin with npm run");
    expect(what({ toolName: "WebFetch", ruleContent: "domain:x.org" }, { toolName: "WebSearch" })).toBe("pages on x.org, and every web search");
    expect(what({ toolName: "mcp__mail__send" }, { toolName: "Read", ruleContent: "//other/**" })).toBe("send of mail, whatever it is given, and reading in /other");
    expect(always.what).toBe("the command echo (a\\b), and every web search, and everything in /other");
    // For exactly this command and a long one, it never comes the same again: no "always", though the folder still counts.
    const long = `curl ${"x".repeat(90)}`;
    const exact = (command: string) => ({ type: "addRules" as const, behavior: "allow" as const, destination: "localSettings" as const, rules: [{ toolName: "Bash", ruleContent: command }] });
    expect(alwaysOf([exact(long)], long)).toBeNull();
    expect(alwaysOf([exact("a\nb")], "a\nb")).toBeNull();
    expect(alwaysOf([exact("git status")], "git status")!.what).toBe("this command");
    expect(alwaysOf([exact("curl:*")], long)!.what).toBe("commands that begin with curl");
    expect(alwaysOf([exact(long), suggestions[2]!], long)).toMatchObject({ rules: [], what: "everything in /other" });
    expect(alwaysOf([suggestions[3]!])).toBeNull();
    expect(alwaysOf()).toBeNull();

    const got: (PermissionResult | null)[] = [];
    const { run } = fakeQuery(async function* (_t, options) {
      for (const s of [suggestions, suggestions, [suggestions[2]!], []]) got.push(await options.canUseTool!("Bash", { command: "x" }, { signal: new AbortController().signal, suggestions: s } as never));
      yield result();
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "/films/sea", mcp: null });
    const events: ProviderEvent[] = [];
    const replies = ["always", "once", "always", "no"] as const;
    let n = 0;
    await session.send("go", (e) => {
      events.push(e);
      if (e.type === "approval.needed") session.approve(e.approvalId, replies[n++]!);
    });
    expect(got).toEqual([
      { behavior: "allow", updatedInput: { command: "x" }, updatedPermissions: always.updates },
      { behavior: "allow", updatedInput: { command: "x" } },
      { behavior: "allow", updatedInput: { command: "x" }, updatedPermissions: [suggestions[2]] },
      { behavior: "deny", message: expect.stringMatching(/^The user didn't allow this\. .*Don't try to reach the same thing another way/) },
    ]);
    expect(events.filter((e) => e.type === "approval.needed").map((e) => e.type === "approval.needed" && e.more?.for)).toEqual(["always", "always", "chat", undefined]);
    expect(events.filter((e) => e.type === "rules.added")).toEqual([{ type: "rules.added", turnId: "t1", rules: always.rules }]);
  });

  it("says which models answered, a helper's too, each turn anew", async () => {
    const from = (model: string) => ({ type: "assistant", parent_tool_use_id: null, message: { model, content: [] } }) as unknown as SDKMessage;
    let turn = 0;
    const { run } = fakeQuery(async function* () {
      if (turn++) yield from("<synthetic>");
      else yield* [from("claude-opus-5-6"), from("claude-haiku-5-5"), from("claude-opus-5-6")];
      yield result();
    });
    const session = await new ClaudeProvider(run).open({ cwd: "/work", mcp: null });
    const events: ProviderEvent[] = [];
    await session.send("hi", (e) => void events.push(e));
    await session.send("again", (e) => void events.push(e));
    expect(events.filter((e) => e.type === "turn.done")).toMatchObject([{ models: ["claude-opus-5-6", "claude-haiku-5-5"] }, { status: "completed" }]);
    expect(events.at(-1)).not.toHaveProperty("models");
  });

  it("says what to do about a Claude it can't start, and starts nothing", async () => {
    const run = vi.fn();
    const claude = new ClaudeProvider(run, "C:\\npm\\claude.cmd");
    // So that a good one is looked for again, and the setup offered.
    expect(claude.installed).toBe(false);
    await expect(claude.open({ cwd: "/work", mcp: null })).rejects.toThrow(/Update it, or install it with Anthropic's own installer/);
    await expect(claude.models("/work", new AbortController().signal)).rejects.toThrow(/can't start this Claude Code/);
    expect(run).not.toHaveBeenCalled();
  });

  it("counts captions made from speech as an edit that landed", () => {
    expect(landedRevision("tomada", "captions_make", '{"revision":7,"summary":"12 captions"}')).toEqual({ revision: 7 });
    expect(landedRevision("tomada", "transcribe", '{"revision":7}')).toBeNull();
  });

  it("counts taking ums out as an edit only when something was cut", () => {
    expect(landedRevision("tomada", "speech_tighten", '{"out":[["um",1200,1500,1200]],"revision":8,"state_hash":"ab"}')).toEqual({ revision: 8 });
    // Listed, or nothing to take out: the revision is the one that was there.
    expect(landedRevision("tomada", "speech_tighten", '{"out":[["um",1200,1500,1200]],"revision":7,"summary":"1 um would go"}')).toBeNull();
    expect(landedRevision("tomada", "edit_apply", '{"ops":[{"op":"take_out","changed":{"clips":3},"new_clips":["a"]}],"revision":9,"state_hash":"ab"}')).toEqual({ revision: 9 });
  });

  it("maps a turn to the event stream: text, a Tomada edit that landed, the end", async () => {
    const { run } = fakeQuery(async function* () {
      yield text("Cutting ");
      yield toolUse("tu1", "mcp__tomada__edit_apply", { ops: [] });
      yield toolResult("tu1", '{"revision":5,"ops":[]}');
      yield text("done.");
      yield result();
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    await session.send("Cut the pause", (e) => events.push(e));
    expect(events).toEqual([
      { type: "turn.started", turnId: "t1" },
      { type: "session", sessionId: "s-1" },
      { type: "text.delta", turnId: "t1", text: "Cutting " },
      { type: "tool.started", turnId: "t1", toolId: "tu1", server: "tomada", name: "edit_apply", input: { ops: [] } },
      { type: "tool.finished", turnId: "t1", toolId: "tu1", ok: true },
      { type: "edit.landed", turnId: "t1", toolId: "tu1", tool: "edit_apply", revision: 5 },
      { type: "text.delta", turnId: "t1", text: "done." },
      { type: "turn.done", turnId: "t1", status: "completed" },
    ]);
  });

  it("asks the user through the permission callback, and a failed tool or turn says so", async () => {
    let answer: PermissionResult | null | undefined;
    const { run } = fakeQuery(async function* (_t, options) {
      answer = await options.canUseTool!("Read", { file_path: "/other/win.ini" }, { signal: new AbortController().signal, title: "Claude wants to read win.ini", toolUseID: "r1" } as never);
      yield toolUse("tu2", "mcp__tomada__edit_apply", {});
      yield toolResult("tu2", "stale_revision", true);
      yield result("error_during_execution");
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "/films/sea", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("Read win.ini", (e) => {
      events.push(e);
      if (e.type === "approval.needed") session.approve(e.approvalId, "no");
    });
    await done;
    expect(events.find((e) => e.type === "approval.needed")).toMatchObject({ title: "Read outside this project", detail: "/other/win.ini" });
    expect(answer).toMatchObject({ behavior: "deny", message: expect.stringContaining("tell them what is missing") });
    expect(events.find((e) => e.type === "tool.finished")).toMatchObject({ ok: false, error: "stale_revision" });
    expect(events.some((e) => e.type === "edit.landed")).toBe(false);
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "t1", status: "failed", error: "It stopped." });
  });

  it("says of a step that the user didn't allow it or stopped it, not what Claude Code tells Claude", async () => {
    const { run } = fakeQuery(async function* (_t, options) {
      yield toolUse("n", "Bash", { command: "rm a" });
      const no = await options.canUseTool!("Bash", { command: "rm a" }, { signal: new AbortController().signal, toolUseID: "n" } as never);
      yield toolResult("n", (no as { message: string }).message, true);
      yield toolUse("s", "Bash", { command: "ping" });
      yield text("Waiting.");
      await new Promise((r) => setTimeout(r, 5));
      yield toolResult("s", "The user doesn't want to proceed with this tool use. STOP what you are doing and wait.", true);
      yield result("error_during_execution");
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "/films/sea", mcp: null });
    const events: ProviderEvent[] = [];
    await session.send("go", (e) => {
      events.push(e);
      if (e.type === "approval.needed") session.approve(e.approvalId, "no");
      if (e.type === "text.delta") void session.interrupt();
    });
    expect(events.filter((e) => e.type === "tool.finished")).toEqual([
      { type: "tool.finished", turnId: "t1", toolId: "n", ok: false, why: "declined" },
      { type: "tool.finished", turnId: "t1", toolId: "s", ok: false, why: "stopped" },
    ]);
  });

  it("asks the user its questions with their choices, with full access too, and says so when they leave one", async () => {
    const got: (PermissionResult | null)[] = [];
    const input = { questions: [{ question: "Which colour?", header: "Colour", options: [{ label: "Red", description: "Warm" }, { label: "Blue" }] }, { question: "Which sizes?", multiSelect: true, options: [{ label: "S" }, { label: "L" }] }] };
    const { run } = fakeQuery(async function* (_t, options) {
      for (let i = 0; i < 2; i++) got.push(await options.canUseTool!("AskUserQuestion", input, { signal: new AbortController().signal } as never));
      yield result();
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "/films/sea", mcp: null, access: "full" });
    const events: ProviderEvent[] = [];
    await session.send("go", (e) => {
      events.push(e);
      if (e.type !== "question.needed") return;
      if (events.filter((x) => x.type === "question.needed").length === 1) session.answer(e.approvalId, { "Which colour?": ["Red"], "Which sizes?": ["S", "XL"] });
      else session.approve(e.approvalId, "no");
    });
    expect(events.find((e) => e.type === "question.needed")).toMatchObject({ questions: [{ id: "Which colour?", question: "Which colour?", header: "Colour", options: [{ label: "Red", description: "Warm" }, { label: "Blue" }] }, { id: "Which sizes?", several: true }] });
    expect(got[0]).toEqual({ behavior: "allow", updatedInput: { ...input, answers: { "Which colour?": "Red", "Which sizes?": "S, XL" } } });
    expect(got[1]).toMatchObject({ behavior: "deny", message: expect.stringContaining("didn't answer") });
  });

  it("says what it left running, and shows the turn it begins by itself once that has ended", async () => {
    const task = (tasks: object[]) => ({ type: "system", subtype: "background_tasks_changed", tasks }) as unknown as SDKMessage;
    const starts = { type: "stream_event", parent_tool_use_id: null, event: { type: "message_start" } } as unknown as SDKMessage;
    const itsEnd = { type: "result", subtype: "success", origin: { kind: "task-notification" } } as unknown as SDKMessage;
    const { run } = fakeQuery(async function* (t) {
      if (t === "one") yield* [task([{ task_id: "b1", description: "npm run dev" }, { task_id: "w", description: "watching", ambient: true }]), result(), task([]), starts, text("It is ready."), toolUse("x", "Bash", { command: "ls" }), toolResult("x", "a.txt\n"), itsEnd];
      // A request that came in on it: its end isn't the request's.
      else yield* [itsEnd, text("Yours."), result()];
    });
    const own: ProviderEvent[] = [];
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "/films/sea", mcp: null }, (e) => own.push(e));
    const heard: ProviderEvent[] = [];
    await session.send("one", (e) => heard.push(e));
    await vi.waitFor(() => expect(own.at(-1)).toMatchObject({ type: "turn.done" }));
    expect(own).toEqual([
      { type: "background", tasks: [{ id: "b1", what: "npm run dev" }] },
      { type: "background", tasks: [] },
      { type: "turn.started", turnId: "t2", own: true },
      { type: "text.delta", turnId: "t2", text: "It is ready." },
      { type: "tool.started", turnId: "t2", toolId: "x", name: "Bash", input: { command: "ls" } },
      { type: "tool.finished", turnId: "t2", toolId: "x", ok: true, output: "a.txt" },
      { type: "turn.done", turnId: "t2", status: "completed" },
    ]);
    expect(heard.map((e) => e.type)).toEqual(["turn.started", "session", "turn.done"]);
    const two: ProviderEvent[] = [];
    await session.send("two", (e) => two.push(e));
    expect(two.map((e) => e.type)).toEqual(["turn.started", "text.delta", "turn.done"]);
  });

  it("interrupts: what waits is declined and the turn ends interrupted", async () => {
    let answer: PermissionResult | null | undefined;
    const { run, seen } = fakeQuery(async function* (_t, options) {
      answer = await options.canUseTool!("Bash", { command: "rm -rf /" }, { signal: new AbortController().signal } as never);
      yield result("error_during_execution");
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    const done = session.send("go", (e) => {
      events.push(e);
      if (e.type === "approval.needed") void session.interrupt();
    });
    await done;
    expect(seen.interrupted).toBe(1);
    expect(answer).toMatchObject({ behavior: "deny" });
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "t1", status: "interrupted" });
  });

  it("keeps one conversation across turns", async () => {
    const { run, seen } = fakeQuery(async function* (t) {
      yield text(`re: ${t}`);
      yield result();
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    await session.send("one", (e) => events.push(e));
    await session.send("two", (e) => events.push(e));
    expect(seen.prompts).toEqual(["one", "two"]);
    expect(events.filter((e) => e.type === "session")).toHaveLength(1);
    expect(events.filter((e) => e.type === "turn.done").map((e) => e.turnId)).toEqual(["t1", "t2"]);
  });

  it("fails a turn on a signed-out Claude, whose result is a success marked as an error", async () => {
    const { run } = fakeQuery(async function* () {
      yield { type: "result", subtype: "success", is_error: true, result: "Invalid API key · Run /login" } as unknown as SDKMessage;
    });
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null });
    const events: ProviderEvent[] = [];
    await session.send("hi", (e) => events.push(e));
    expect(events.at(-1)).toEqual({ type: "turn.done", turnId: "t1", status: "failed", error: "Claude Code isn't signed in. Sign in, then send again.", rejected: "signIn" });
  });

  it("says a login can fix it only when Claude runs on its login, not a gateway or key (founder's setup)", async () => {
    const ended = async (env: Record<string, string>, result: string) => {
      const { run } = fakeQuery(async function* () {
        yield { type: "result", subtype: "success", is_error: true, result } as unknown as SDKMessage;
      });
      const session = await new ClaudeProvider(run, undefined, () => env).open({ cwd: "C:/work", model: "claude-nope-9", mcp: null });
      const events: ProviderEvent[] = [];
      await session.send("hi", (e) => events.push(e));
      return events.at(-1) as { error?: string; rejected?: string };
    };
    const signedOut = "Claude Code isn't signed in. Sign in, then send again.";
    const rejected = "Claude Code rejected its sign-in. Check that the claude CLI works in a terminal, and your Claude Code gateway or key settings.";
    const expired = 'Please run /login · API Error: 401 {"error":"token expired"} · https://gw.example';
    expect(await ended({}, expired)).toMatchObject({ error: signedOut, rejected: "signIn" });
    for (const name of ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"]) {
      expect(await ended({ [name]: "x" }, expired)).toMatchObject({ error: rejected, rejected: "key" });
      expect(await ended({ [name]: "x" }, "Invalid API key · Fix external API key")).toMatchObject({ error: rejected, rejected: "key" });
    }
    expect(await ended({ ANTHROPIC_BASE_URL: "" }, "API Error: 401")).toMatchObject({ rejected: "signIn" }); // set but empty is not set
    expect(await ended({ CLAUDE_CODE_USE_BEDROCK: "0" }, "API Error: 401")).toMatchObject({ rejected: "signIn" }); // switched off
    expect(await ended({}, "Not logged in · Please run /login")).toMatchObject({ rejected: "signIn" });
    // Signed in, with an account that can't use it. A limit that is used up passes: it stays in their words.
    expect(await ended({}, "Your account does not have access to Claude Code. Please run /login")).toMatchObject({ error: "This account can't use Claude Code. It needs a paid plan.", rejected: "plan" });
    expect((await ended({}, "You've hit your usage limit. Upgrade to Pro to continue")).rejected).toBeUndefined();
    // Nor is a paying person told that they need a plan.
    for (const other of ["Your organization does not have access to Claude. Contact your administrator.", "Your account does not have access to claude-opus-4-1", "This model requires a Max plan", "Usage limit reached. More usage requires a Max plan"]) expect((await ended({}, other)).rejected, other).not.toBe("plan");
    // A gateway's words for a model it doesn't have (this PC's), and Claude's own.
    for (const none of ["API Error: 400 unknown provider for model claude-nope-9", "There's an issue with the selected model (claude-nope-9). It may not exist or you may not have access to it."]) {
      expect(await ended({ ANTHROPIC_BASE_URL: "x" }, none)).toMatchObject({ error: "The model Claude Nope 9 isn't available to Claude Code here. Choose another model, then send again.", rejected: "model" });
    }
    const other = await ended({ ANTHROPIC_BASE_URL: "x" }, "Prompt is too long");
    expect([other.error, other.rejected]).toEqual(["Prompt is too long", undefined]);
  });

  it("fails every turn at once after the query has died, instead of waiting on it", async () => {
    const run: QueryFn = () => {
      async function* dies(): AsyncGenerator<SDKMessage, void> {
        throw new Error("Claude Code process exited with code 1");
      }
      return dies() as Query;
    };
    const session = await new ClaudeProvider(run, undefined, () => ({})).open({ cwd: "C:/work", mcp: null });
    await Promise.resolve();
    for (const turnId of ["t1", "t2"]) {
      if (turnId === "t2") expect(session.dead).toBe("Claude Code process exited with code 1");
      const events: ProviderEvent[] = [];
      await session.send("hi", (e) => events.push(e));
      expect(events).toEqual([
        { type: "turn.started", turnId },
        { type: "turn.done", turnId, status: "failed", error: "Claude Code process exited with code 1" },
      ]);
    }
  });

  it("won't open without an installed Claude, rather than fall back to the SDK's own", async () => {
    const { run } = fakeQuery(async function* () {});
    await expect(new ClaudeProvider(run, null).open({ cwd: "C:/work", mcp: null })).rejects.toThrow("Claude Code isn't installed (not found on PATH).");
  });

  it("names tools by server", () => {
    expect(splitToolName("mcp__tomada__edit_apply")).toEqual({ server: "tomada", name: "edit_apply" });
    expect(splitToolName("Read")).toEqual({ name: "Read" });
  });
});

describe("Claude's environment", () => {
  const settings = (body: string) => {
    const dir = mkdtempSync(join(tmpdir(), "tomada-claude-"));
    mkdirSync(join(dir, ".claude"));
    writeFileSync(join(dir, ".claude", "settings.json"), body);
    return dir;
  };

  it("puts the env block of the user's settings over the process env, and nothing else from the file", () => {
    const home = settings(JSON.stringify({ env: { ANTHROPIC_BASE_URL: "https://gw.example", ANTHROPIC_CUSTOM_HEADERS: "x: 1", N: 3 }, hooks: { Stop: [] } }));
    expect(claudeEnv({ PATH: "C:/bin", ANTHROPIC_BASE_URL: "https://shell.example" }, home)).toEqual({
      PATH: "C:/bin",
      ANTHROPIC_BASE_URL: "https://gw.example",
      ANTHROPIC_CUSTOM_HEADERS: "x: 1",
    });
  });

  it("reads the settings from CLAUDE_CONFIG_DIR when it's set", () => {
    const moved = join(settings(JSON.stringify({ env: { ANTHROPIC_AUTH_TOKEN: "moved" } })), ".claude");
    const home = settings(JSON.stringify({ env: { ANTHROPIC_AUTH_TOKEN: "home" } }));
    expect(claudeEnv({ CLAUDE_CONFIG_DIR: moved }, home).ANTHROPIC_AUTH_TOKEN).toBe("moved");
  });

  it("adds nothing for bad JSON, a missing file or no env block", () => {
    expect(claudeEnv({ PATH: "C:/bin" }, settings("{ not json"))).toEqual({ PATH: "C:/bin" });
    expect(claudeEnv({ PATH: "C:/bin" }, join(tmpdir(), "tomada-no-such-home"))).toEqual({ PATH: "C:/bin" });
    expect(claudeEnv({ PATH: "C:/bin" }, settings(JSON.stringify({ env: ["A=1"] })))).toEqual({ PATH: "C:/bin" });
  });
});

describe("Claude's models", () => {
  const levels: ModelInfo["supportedEffortLevels"] = ["low", "medium", "high"];
  const list: ModelInfo[] = [
    { value: "default", resolvedModel: "claude-opus-5-6", displayName: "Default (recommended)", description: "", supportsEffort: true, supportedEffortLevels: levels },
    { value: "opus", resolvedModel: "claude-opus-5-6", displayName: "Opus", description: "", supportsEffort: true, supportedEffortLevels: levels },
    { value: "opus[1m]", resolvedModel: "claude-opus-5-6", displayName: "Opus (1M)", description: "" },
    { value: "gw/custom:1", displayName: "gw/custom:1", description: "" },
  ];

  it("keeps the exact model behind each alias, the default as the default, and only the efforts reported", () => {
    expect(claudeModels(list)).toEqual([
      { model: null, name: "Default (recommended)", detail: "claude-opus-5-6", efforts: levels, isDefault: true },
      { model: "claude-opus-5-6", name: "Opus", detail: "claude-opus-5-6", efforts: levels },
      { model: "opus[1m]", name: "Opus (1M)", detail: "claude-opus-5-6", efforts: [] }, // the same model by another name: still its own choice
      { model: "gw/custom:1", name: "gw/custom:1", efforts: [] },
    ]);
  });

  it("asks the installed Claude with the user's environment, sends it nothing, and closes it", async () => {
    let closed = 0;
    const seen: Options[] = [];
    const run = (({ options }: { options: Options }) => {
      seen.push(options);
      return { supportedModels: async () => list, close: () => closed++ } as unknown as Query;
    }) as QueryFn;
    expect(await new ClaudeProvider(run, "C:/claude.exe", () => ({ ANTHROPIC_BASE_URL: "https://gw.example" })).models("C:/work", new AbortController().signal)).toHaveLength(4);
    expect(seen[0]).toMatchObject({ cwd: "C:/work", pathToClaudeCodeExecutable: "C:/claude.exe", env: { ANTHROPIC_BASE_URL: "https://gw.example" }, tools: [], settingSources: [], strictMcpConfig: true });
    const failing = (() => ({ supportedModels: async () => Promise.reject(new Error("no")), close: () => closed++ }) as unknown as Query) as QueryFn;
    await expect(new ClaudeProvider(failing, "C:/claude.exe", () => ({})).models("C:/work", new AbortController().signal)).rejects.toThrow("no");
    expect(closed).toBe(2);
    await expect(new ClaudeProvider(run, null).models("C:/work", new AbortController().signal)).rejects.toThrow("isn't installed");
  });
});
