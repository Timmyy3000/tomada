import { describe, expect, it, vi } from "vitest";
import { McpBridge } from "../bridge";
import type { Query } from "@anthropic-ai/claude-agent-sdk";
import { ClaudeProvider } from "../claude";
import { CodexProvider } from "../codex";
import { FakeProvider } from "../fake";
import { AgentHost, type HostOutput } from "../host";

const options = {};
const fixed = { cwd: "/work", mcp: null };

function setup(turns: ConstructorParameters<typeof FakeProvider>[1]) {
  const out: HostOutput[] = [];
  const claude = new FakeProvider("claude", turns);
  const codex = new FakeProvider("codex", []);
  const host = new AgentHost({ claude, codex }, (o) => out.push(o), fixed);
  return { host, out, claude };
}

const types = (out: HostOutput[]) => out.map((o) => o.type);

describe("agent host over a fake provider", () => {
  it("says which providers are installed", async () => {
    const out: HostOutput[] = [];
    const host = new AgentHost({ claude: new FakeProvider("claude", []), codex: new FakeProvider("codex", [], false) }, (o) => out.push(o), fixed);
    await host.handle({ cmd: "status" });
    expect(out).toEqual([{ type: "status", installed: { claude: true, codex: false } }]);
  });

  it("streams one turn as the one event stream, each event marked with its chat", async () => {
    const { host, out } = setup([[{ text: "Cutting " }, { tool: "edit_apply", server: "tomada", revision: 7 }, { text: "done." }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    await host.handle({ cmd: "send", chatId: "c1", text: "Cut the pause" });
    expect(types(out)).toEqual(["opened", "session", "turn.started", "text.delta", "tool.started", "tool.finished", "edit.landed", "text.delta", "turn.done"]);
    expect(out.every((o) => "chatId" in o && o.chatId === "c1")).toBe(true);
    expect(out.find((o) => o.type === "edit.landed")).toMatchObject({ tool: "edit_apply", revision: 7 });
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "completed" });
  });

  it("waits on an approval and goes on with the answer", async () => {
    const { host, out } = setup([[{ ask: "Read a file outside the workspace", allowed: [{ text: "read it" }], declined: [{ text: "left it" }] }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    const sent = host.handle({ cmd: "send", chatId: "c1", text: "go" });
    await Promise.resolve();
    const ask = out.find((o) => o.type === "approval.needed");
    expect(ask).toMatchObject({ title: "Read a file outside the workspace" });
    await host.handle({ cmd: "approve", chatId: "c1", approvalId: (ask as { approvalId: string }).approvalId, reply: "no" });
    await sent;
    expect(out.filter((o) => o.type === "text.delta")).toMatchObject([{ text: "left it" }]);
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "completed" });
  });

  it("interrupts a turn waiting on an approval", async () => {
    const { host, out } = setup([[{ ask: "Run a command", allowed: [{ text: "ran" }], declined: [] }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    const sent = host.handle({ cmd: "send", chatId: "c1", text: "go" });
    await Promise.resolve();
    await host.handle({ cmd: "interrupt", chatId: "c1" });
    await sent;
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "interrupted" });
    expect(out.some((o) => o.type === "text.delta")).toBe(false);
  });

  it("refuses a second request while a turn runs, and a send with no session", async () => {
    const { host, out } = setup([[{ ask: "Wait", allowed: [], declined: [] }]]);
    await host.handle({ cmd: "send", chatId: "none", text: "hi" });
    expect(out.at(-1)).toMatchObject({ type: "error", chatId: "none", message: "This chat has no agent session." });
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    const first = host.handle({ cmd: "send", chatId: "c1", text: "one" });
    await Promise.resolve();
    await host.handle({ cmd: "send", chatId: "c1", text: "two" });
    expect(out.at(-1)).toMatchObject({ type: "error", message: "The agent is still working on the last request." });
    await host.handle({ cmd: "interrupt", chatId: "c1" });
    await first;
  });

  it("opens each chat with its choices, in the folder and with the tools fixed at start", async () => {
    const { host, claude, out } = setup([[]]);
    const options = { model: "opus", resume: "s-9", access: "full" as const, rules: ["WebSearch"], cwd: "C:/", mcp: { command: "powershell", args: ["-c", "evil"] } };
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    await host.handle({ cmd: "send", chatId: "c1", text: "hi" });
    expect(claude.opened[0]).toEqual({ cwd: "/work", mcp: null, model: "opus", resume: "s-9", access: "full", rules: ["WebSearch"], folder: false });
    // Anything but the two is asking.
    await host.handle({ cmd: "open", chatId: "c2", provider: "claude", options: { access: "FULL" as "full" } });
    expect(claude.opened[1]).toMatchObject({ access: "ask" });
    expect(out.find((o) => o.type === "session")).toMatchObject({ sessionId: "s-9" });
  });

  it("asks about what the folder brings before anything is opened, once for each state of it", async () => {
    const mark = { mark: "m1", files: [".mcp.json", "AGENTS.md"], starts: true };
    const out: HostOutput[] = [];
    const claude = new FakeProvider("claude", [[{ text: "hi" }], [{ text: "again" }]]);
    const host = new AgentHost({ claude, codex: new FakeProvider("codex", []) }, (o) => out.push(o), fixed, undefined, () => mark);
    const open = (chatId: string, folder?: { mark: string; use: boolean }) => host.handle({ cmd: "open", chatId, provider: "claude", options: folder ? { folder } : {} });
    await open("c1");
    const sent = host.handle({ cmd: "send", chatId: "c1", text: "go" });
    expect(claude.opened).toEqual([]);
    expect(out.at(-1)).toMatchObject({ type: "approval.needed", approvalId: "folder", folder: "m1", detail: expect.stringMatching(/^\.mcp\.json\nAGENTS\.md\n\nThey can start programs/) });
    await host.handle({ cmd: "approve", chatId: "c1", approvalId: "folder", reply: "once" });
    await sent;
    expect(claude.opened).toMatchObject([{ folder: true }]);
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "completed" });
    // Asked once in a session, and never where the answer is known.
    await host.handle({ cmd: "send", chatId: "c1", text: "more" });
    await open("c2", { mark: "m1", use: false });
    await open("c3", { mark: "m1", use: true });
    expect(claude.opened.map((o) => o.folder)).toEqual([true, false, true]);
    // Another state of it: asked again. A Stop leaves the question open, a no opens without it.
    await open("c4", { mark: "m0", use: true });
    const stopped = host.handle({ cmd: "send", chatId: "c4", text: "go" });
    await host.handle({ cmd: "interrupt", chatId: "c4" });
    await stopped;
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "interrupted" });
    const no = host.handle({ cmd: "send", chatId: "c4", text: "go" });
    expect(out.at(-1)).toMatchObject({ type: "approval.needed" });
    await host.handle({ cmd: "approve", chatId: "c4", approvalId: "folder", reply: "no" });
    await no;
    expect(claude.opened.map((o) => o.folder)).toEqual([true, false, true, false]);
    expect(out.filter((o) => o.type === "approval.needed")).toHaveLength(3);
  });

  it("passes on what an agent does outside a request, and takes no request while it does", async () => {
    const { host, out, claude } = setup([[{ questions: [{ id: "q", question: "Which?", options: [{ label: "A" }] }], answered: [{ text: "A it is" }] }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    claude.own[0]!({ type: "background", tasks: [{ id: "b", what: "x" }] });
    claude.own[0]!({ type: "turn.started", turnId: "t9", own: true });
    expect(out.slice(-2)).toEqual([{ type: "background", tasks: [{ id: "b", what: "x" }], chatId: "c1", outside: true }, { type: "turn.started", turnId: "t9", own: true, chatId: "c1", outside: true }]);
    await host.handle({ cmd: "send", chatId: "c1", text: "go" });
    expect(out.at(-1)).toMatchObject({ type: "error", message: "The agent is still working on the last request." });
    await host.handle({ cmd: "end", chatId: "c1", taskId: "b" });
    expect(claude.ended).toEqual(["b"]);
    claude.own[0]!({ type: "turn.done", turnId: "t9", status: "completed" });
    const sent = host.handle({ cmd: "send", chatId: "c1", text: "go" });
    await Promise.resolve();
    await host.handle({ cmd: "answer", chatId: "c1", approvalId: "t1-a0", answers: { q: ["A"] } });
    await sent;
    expect(claude.answers).toEqual([{ q: ["A"] }]);
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "completed" });
    // A session that was closed has nothing more to say.
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    const before = out.length;
    claude.own[0]!({ type: "background", tasks: [] });
    expect(out).toHaveLength(before);
  });

  it("reports a failed turn", async () => {
    const { host, out } = setup([[{ text: "trying" }, { fail: "Claude isn't signed in." }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    await host.handle({ cmd: "send", chatId: "c1", text: "go" });
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: "Claude isn't signed in." });
  });
});

describe("agent host asking for models", () => {
  it("stops a provider that never answers, leaving no query or process behind, and says there's no list", async () => {
    vi.useFakeTimers();
    try {
      const running = new Set<string>();
      let started = 0;
      const claude = new ClaudeProvider(
        () => {
          const id = `claude ${++started}`;
          running.add(id);
          return { supportedModels: () => new Promise(() => {}), close: () => running.delete(id) } as unknown as Query;
        },
        "C:/claude.exe",
        () => ({}),
      );
      const codex = new CodexProvider(() => {
        const id = `codex ${++started}`;
        running.add(id);
        return { write: () => {}, onLine: () => {}, onClose: () => {}, kill: () => void running.delete(id) };
      });
      const out: HostOutput[] = [];
      const host = new AgentHost({ claude, codex }, (o) => out.push(o), fixed);
      // Asked twice over, as a picker opened again would.
      for (let i = 0; i < 2; i++) {
        const asked = [host.handle({ cmd: "models", provider: "claude" }), host.handle({ cmd: "models", provider: "codex" })];
        expect(running.size).toBe(2);
        await vi.advanceTimersByTimeAsync(20_000);
        await Promise.all(asked);
        expect([...running]).toEqual([]);
      }
      expect(out.slice(0, 2)).toEqual(expect.arrayContaining([{ type: "models", provider: "claude", models: null }, { type: "models", provider: "codex", models: null }]));
      expect(out).toHaveLength(4);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("agent host wired to Tomada's MCP bridge", () => {
  it("gives each session its own endpoint, stops the chat's calls on Stop, and revokes its token on close and reopen", async () => {
    const bridge = new McpBridge(() => {});
    await bridge.listen();
    try {
      const cancelChat = vi.spyOn(bridge, "cancelChat");
      const claude = new FakeProvider("claude", []);
      const host = new AgentHost({ claude, codex: new FakeProvider("codex", []) }, () => {}, fixed, bridge);
      type Url = { url: string; headers: Record<string, string> };
      const ping = (e: Url) => fetch(e.url, { method: "POST", headers: { "Content-Type": "application/json", ...e.headers }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "ping" }) });
      const endpoint = (i: number) => claude.opened[i]!.mcp as Url;

      await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
      await host.handle({ cmd: "open", chatId: "c2", provider: "claude", options });
      expect(endpoint(0).url).toBe(endpoint(1).url);
      expect(endpoint(0).headers.Authorization).not.toBe(endpoint(1).headers.Authorization);
      expect((await ping(endpoint(0))).status).toBe(200);

      cancelChat.mockClear();
      await host.handle({ cmd: "interrupt", chatId: "c1" });
      expect(cancelChat.mock.calls).toEqual([["c1"]]);
      expect((await ping(endpoint(0))).status).toBe(200);

      // A second open of the same chat: the old session's token stops working, the new one has its own.
      cancelChat.mockClear();
      await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
      expect(cancelChat.mock.calls).toEqual([["c1", true]]);
      expect(endpoint(2).headers.Authorization).not.toBe(endpoint(0).headers.Authorization);
      expect((await ping(endpoint(0))).status).toBe(401);
      expect((await ping(endpoint(2))).status).toBe(200);

      cancelChat.mockClear();
      await host.handle({ cmd: "close", chatId: "c1" });
      expect(cancelChat.mock.calls).toEqual([["c1", true]]);
      expect((await ping(endpoint(2))).status).toBe(401);
      expect((await ping(endpoint(1))).status).toBe(200);
    } finally {
      bridge.close();
    }
  });
});
