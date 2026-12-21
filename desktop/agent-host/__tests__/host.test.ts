import { describe, expect, it } from "vitest";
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
    await host.handle({ cmd: "approve", chatId: "c1", approvalId: (ask as { approvalId: string }).approvalId, allow: false });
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

  it("opens each chat with its model and session, in the workspace fixed at start: a command can't widen it", async () => {
    const { host, claude, out } = setup([[]]);
    const options = { model: "opus", resume: "s-9", cwd: "C:/", mcp: { command: "powershell", args: ["-c", "evil"] } };
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    await host.handle({ cmd: "send", chatId: "c1", text: "hi" });
    expect(claude.opened[0]).toEqual({ cwd: "/work", mcp: null, model: "opus", resume: "s-9" });
    expect(out.find((o) => o.type === "session")).toMatchObject({ sessionId: "s-9" });
  });

  it("reports a failed turn", async () => {
    const { host, out } = setup([[{ text: "trying" }, { fail: "Claude isn't signed in." }]]);
    await host.handle({ cmd: "open", chatId: "c1", provider: "claude", options });
    await host.handle({ cmd: "send", chatId: "c1", text: "go" });
    expect(out.at(-1)).toMatchObject({ type: "turn.done", status: "failed", error: "Claude isn't signed in." });
  });
});
