import { McpBridge } from "../../../../agent-host/bridge";
import type { AgentProvider, AgentSession, ProviderEvent, SessionOptions } from "../../../../agent-host/events";
import { AgentHost, type HostCommand } from "../../../../agent-host/host";
import { AgentLink } from "../../agent";
import { EngineClient } from "../engineClient";
import { framesToTime } from "../time";
import type { LineTransport } from "../transport";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Slice 3 end to end, on the real engine (TOMADA_MCP): an agent adds a clip through Tomada's MCP in the agent host,
 * the app runs the call on an engine of its own, and the open project catches the new clip from its watch.
 * The provider is scripted: it speaks MCP over HTTP to the endpoint it was given, as Claude or Codex would.
 */
const BIN = env("TOMADA_MCP");

type Rpc = { result?: { structuredContent?: Record<string, unknown>; tools?: { name: string }[]; isError?: boolean }; error?: { message: string } };

/** A provider whose one turn lists the tools, reads the head and adds `clip` at 0 on V1. */
function scriptedAgent(project: string, media: string, log: string[]): AgentProvider {
  const open = async (options: SessionOptions): Promise<AgentSession> => {
    const mcp = options.mcp;
    if (!mcp || !("url" in mcp)) throw new Error("No Tomada MCP endpoint.");
    let id = 0;
    const rpc = async (method: string, params: unknown): Promise<Rpc> => {
      const r = await fetch(mcp.url, { method: "POST", headers: { "Content-Type": "application/json", ...mcp.headers }, body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }) });
      return (await r.json()) as Rpc;
    };
    return {
      send: async (_text, emit: (e: ProviderEvent) => void) => {
        emit({ type: "turn.started", turnId: "t1" });
        await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "scripted", version: "1" } });
        const tools = (await rpc("tools/list", {})).result?.tools?.map((t) => t.name) ?? [];
        log.push(`tools:${tools.includes("edit_apply") && !tools.includes("project_watch")}`);
        const status = await rpc("tools/call", { name: "project_status", arguments: { project } });
        const revision = Number(status.result?.structuredContent?.revision);
        const second = framesToTime(30, { n: 30n, d: 1n });
        const added = await rpc("tools/call", {
          name: "edit_apply",
          arguments: { project, expected_revision: revision, batch_id: "agent-1", label: "Add clip", ops: [{ op: "add_clip", id: "agentclip", media, stream: "video", track: 0, start: "0", source_in: "0", duration: second }] },
        });
        log.push(`edit:${added.result?.isError === false ? added.result.structuredContent?.revision : JSON.stringify(added)}`);
        emit({ type: "turn.done", turnId: "t1", status: "completed" });
      },
      approve: () => {},
      interrupt: async () => {},
      close: () => {},
    };
  };
  return { id: "claude", installed: true, open, models: async () => [] };
}

describe.skipIf(!BIN)("the agent edits through Tomada's MCP (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let root: string;
  const procs: NodeTransport[] = [];
  const spawn = async () => {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    return t;
  };

  beforeAll(async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-agent-`));
    await fs.mkdir(`${root}/media`);
    await makeClip(`${root}/media/clip.mp4`);
  }, 60_000);

  afterAll(async () => {
    for (const t of procs) t.close();
    await Promise.all(procs.map((t) => t.exited));
    const fs = await nodeModule<{ rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void> }>("node:fs/promises");
    if (root) await fs.rm(root, { recursive: true, force: true });
  });

  it("adds the clip the agent asked for, and the open timeline catches it", async () => {
    const app = new EngineClient(await spawn(), root, { exportEngine: spawn });
    await app.connect();
    let project = await app.createProject({ name: "Agent", folder: root });
    await app.importPaths(project.id, [`${root}/media/clip.mp4`]);
    project = await app.openProject(project.id);
    expect(project.sequence.clips).toEqual([]);
    let changed = 0;
    const stop = app.watchChanges(project.id, () => changed++, () => {});

    // The agent host as the sidecar runs it, its stdio an in-memory line transport, with the real bridge.
    const log: string[] = [];
    const bridges: McpBridge[] = [];
    const hostSpawn = async (): Promise<LineTransport> => {
      let onLine: (l: string) => void = () => {};
      const out = (o: unknown) => onLine(JSON.stringify(o));
      const bridge = new McpBridge(out);
      bridges.push(bridge);
      const agent = scriptedAgent(project.id, project.media[0]!.id, log);
      await bridge.listen();
      const host = new AgentHost({ claude: agent, codex: agent }, out, { cwd: root, mcp: null }, bridge);
      return { send: (line) => void host.handle(JSON.parse(line) as HostCommand), onLine: (cb) => (onLine = cb), onExit: () => {}, close: () => bridge.close() };
    };
    const link = new AgentLink(hostSpawn, (method, params) => app.agentTools(method, params));
    try {
      const events: ProviderEvent[] = [];
      const r = await link.send("c1", `${root}/${project.id}`, project.id, { id: "m", role: "user", text: "Put the clip at the start", at: 0, references: [] }, { id: "claude:opus" }, (e) => events.push(e));
      expect(r).toEqual({ delivered: true });
      expect(events.at(-1)).toMatchObject({ type: "turn.done", status: "completed" });
      expect(log[0]).toBe("tools:true");
      expect(log[1]).toMatch(/^edit:\d+$/);
      // The edit came from another engine connection, so the app's watch hears it and the project catches up.
      for (let i = 0; i < 100 && changed === 0; i++) await new Promise((res) => setTimeout(res, 50));
      expect(changed).toBeGreaterThan(0);
      const caught = await app.openProject(project.id);
      expect(caught.sequence.clips.map((c) => [c.id, c.trackId, c.start, c.duration])).toEqual([["agentclip", "V1", 0, 30]]);
    } finally {
      stop();
      link.close();
      app.close();
    }
  });
});
