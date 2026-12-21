import { beforeEach, describe, expect, it, vi } from "vitest";

type Handler = (payload: unknown) => void;

class FakeEmitter {
  handlers = new Map<string, Handler[]>();
  on(event: string, cb: Handler) {
    this.handlers.set(event, [...(this.handlers.get(event) ?? []), cb]);
    return this;
  }
  emit(event: string, payload: unknown) {
    for (const cb of this.handlers.get(event) ?? []) cb(payload);
  }
}

const shell = vi.hoisted(() => ({
  last: null as null | { program: string; args: string[]; options: unknown; cmd: unknown },
  spawnError: null as unknown,
  writes: [] as string[],
  kills: 0,
}));

vi.mock("@tauri-apps/plugin-shell", () => {
  class FakeCommand extends FakeEmitter {
    stdout = new FakeEmitter();
    stderr = new FakeEmitter();
    static sidecar(program: string, args: string[], options: unknown) {
      const cmd = new FakeCommand();
      shell.last = { program, args, options, cmd };
      return cmd;
    }
    async spawn() {
      if (shell.spawnError) throw shell.spawnError;
      return {
        pid: 42,
        write: async (data: string) => void shell.writes.push(data),
        kill: async () => void shell.kills++,
      };
    }
  }
  return { Command: FakeCommand };
});

const { spawnEngine, EngineSpawnError, ENGINE_SIDECAR } = await import("../tauriTransport");

interface FakeCmd {
  stdout: FakeEmitter;
  stderr: FakeEmitter;
  emit(event: string, payload: unknown): void;
}
const cmd = () => shell.last!.cmd as FakeCmd;
const bytes = (s: string) => Array.from(new TextEncoder().encode(s));

beforeEach(() => {
  shell.last = null;
  shell.spawnError = null;
  shell.writes = [];
  shell.kills = 0;
});

describe("spawnEngine", () => {
  it("spawns the sidecar with a clean root, raw output and a process group", async () => {
    await spawnEngine("\\\\?\\C:\\Users\\me\\Tomada Test");
    expect(shell.last).toMatchObject({
      program: ENGINE_SIDECAR,
      args: ["--root", "C:\\Users\\me\\Tomada Test", "--no-app"],
      options: { encoding: "raw", processGroup: true },
    });
    expect(shell.last!.options).not.toHaveProperty("env");
  });

  it("splits stdout into lines, queuing until a listener attaches", async () => {
    const t = await spawnEngine("/w");
    cmd().stdout.emit("data", bytes('{"id":1}\n{"id"'));
    const got: string[] = [];
    t.onLine((l) => got.push(l));
    expect(got).toEqual(['{"id":1}']);
    cmd().stdout.emit("data", new TextEncoder().encode(":2}\r\n"));
    expect(got).toEqual(['{"id":1}', '{"id":2}']);
  });

  it("writes newline-terminated lines and refuses embedded newlines", async () => {
    const t = await spawnEngine("/w");
    await t.send('{"jsonrpc":"2.0"}');
    expect(shell.writes).toEqual(['{"jsonrpc":"2.0"}\n']);
    await expect(t.send("a\nb")).rejects.toThrow(/newline/);
  });

  it("reports exit with the stderr tail and flushes a last partial line", async () => {
    const t = await spawnEngine("/w");
    const lines: string[] = [];
    const exits: [number | null, string][] = [];
    t.onLine((l) => lines.push(l));
    t.onExit((code, tail) => exits.push([code, tail]));
    cmd().stderr.emit("data", bytes("[tomada] ffmpeg not found\n"));
    cmd().stdout.emit("data", bytes('{"last":true}'));
    cmd().emit("close", { code: 1, signal: null });
    expect(lines).toEqual(['{"last":true}']);
    expect(exits).toEqual([[1, "[tomada] ffmpeg not found\n"]]);
    await expect(t.send("{}")).rejects.toThrow(/stopped/);

    const late = await new Promise<[number | null, string]>((resolve) => t.onExit((c, s) => resolve([c, s])));
    expect(late[0]).toBe(1);
  });

  it("kills once on close, and not after exit", async () => {
    const t = await spawnEngine("/w");
    await Promise.all([t.close(), t.close()]);
    expect(shell.kills).toBe(1);

    const t2 = await spawnEngine("/w");
    cmd().emit("close", { code: 0, signal: null });
    await t2.close();
    expect(shell.kills).toBe(1);
  });

  it("explains a missing engine", async () => {
    shell.spawnError = "failed to find sidecar binaries/tomada-mcp";
    await expect(spawnEngine("/w")).rejects.toBeInstanceOf(EngineSpawnError);
    await expect(spawnEngine("/w")).rejects.toThrow(/link-engine/);
  });
});
