import { beforeEach, describe, expect, it, vi } from "vitest";

/** The native side as the webview sees it: invoke, and the channel sidecar_start streams to. */
const native = vi.hoisted(() => ({
  calls: [] as { cmd: string; args: Record<string, unknown> }[],
  channel: null as null | { onmessage: (e: unknown) => void },
  fail: null as unknown,
}));

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
    constructor() {
      native.channel = this;
    }
  },
  invoke: async (cmd: string, args: Record<string, unknown>) => {
    native.calls.push({ cmd, args });
    if (cmd === "sidecar_start") {
      if (native.fail) throw native.fail;
      return 7;
    }
    return undefined;
  },
}));

const { spawnAgentHost, spawnEngine, EngineSpawnError } = await import("../tauriTransport");

beforeEach(() => {
  native.calls = [];
  native.channel = null;
  native.fail = null;
});

describe("the agent host, started natively", () => {
  it("asks the native side for the agent on the project file, never naming a program, arguments or environment", async () => {
    const t = await spawnAgentHost("C:/Users/me/Documents/Tomada Test/intro/cut.toma");
    expect(native.calls[0]).toMatchObject({ cmd: "sidecar_start", args: { kind: "agent", path: "C:/Users/me/Documents/Tomada Test/intro/cut.toma" } });
    expect(Object.keys(native.calls[0]!.args).sort()).toEqual(["kind", "onEvent", "path"]);
    await t.send('{"cmd":"status"}');
    expect(native.calls[1]).toEqual({ cmd: "sidecar_write", args: { id: 7, line: '{"cmd":"status"}' } });
    await t.close();
    expect(native.calls[2]).toEqual({ cmd: "sidecar_kill", args: { id: 7 } });
  });

  it("delivers lines, queued until the first listener, then the exit", async () => {
    const t = await spawnAgentHost("C:/p/cut.toma");
    native.channel!.onmessage({ type: "line", line: "a" });
    const lines: string[] = [];
    t.onLine((l) => lines.push(l));
    native.channel!.onmessage({ type: "line", line: "b" });
    const exits: unknown[] = [];
    t.onExit((code, tail) => exits.push([code, tail]));
    native.channel!.onmessage({ type: "exit", code: 2, stderr: "tomada-agent: --root <folder> holds no Tomada project." });
    expect(lines).toEqual(["a", "b"]);
    expect(exits).toEqual([[2, "tomada-agent: --root <folder> holds no Tomada project."]]);
    await expect(t.send("x")).rejects.toThrow("The agent host has stopped.");
  });

  it("says what failed when the native side refuses", async () => {
    native.fail = "C:\\Users\\me is the home folder or holds it";
    await expect(spawnAgentHost("C:/Users/me/cut.toma")).rejects.toBeInstanceOf(EngineSpawnError);
    await expect(spawnAgentHost("C:/Users/me/cut.toma")).rejects.toThrow(/home folder/);
  });
});

describe("the engine, started natively", () => {
  it("asks for the engine on the workspace folder, in its plain form", async () => {
    const t = await spawnEngine("\\\\?\\C:\\Users\\me\\Tomada Test");
    expect(native.calls[0]).toMatchObject({ cmd: "sidecar_start", args: { kind: "engine", path: "C:\\Users\\me\\Tomada Test" } });
    native.channel!.onmessage({ type: "exit", code: null, stderr: "" });
    await expect(t.send("x")).rejects.toThrow("The Tomada engine has stopped.");
  });

  it("points at link-engine when it can't start", async () => {
    native.fail = "program not found";
    await expect(spawnEngine("/w")).rejects.toThrow(/Couldn't start the Tomada engine\. Build it and run scripts\/link-engine/);
  });
});
