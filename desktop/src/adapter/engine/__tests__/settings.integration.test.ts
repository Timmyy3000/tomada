import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Project settings (group 23) against the real engine: a new project made with
 * its canvas, rates and target, then renamed and retimed as one edit, reads the
 * same from a fresh engine. With TOMADA_MCP_OLD set to an engine from before
 * contract 0.24, that engine refuses the project as newer instead of guessing.
 */
const BIN = env("TOMADA_MCP");
const OLD = env("TOMADA_MCP_OLD");

describe.skipIf(!BIN)("project settings against the engine (TOMADA_MCP)", { timeout: 120_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));
  let root = "";
  let id = "";

  const engine = async (bin = BIN!) => {
    const t = await spawnEngine(bin, root);
    procs.push(t);
    return t;
  };

  it("creates with settings, edits them in one step, and reads them back", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-settings-`));

    const client = new EngineClient(await engine(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const created = await client.createProject({
      name: "Settings",
      folder: client.defaultFolder,
      settings: { width: 1080, height: 1920, rate: "25", audioRate: 44100, target: 90 },
    });
    id = created.id;
    expect(created.sequence).toMatchObject({ fps: 25, rate: "25", audioRate: 44100, target: 90, frame: { width: 1080, height: 1920 } });

    const r = await client.applyEdit(id, { type: "settings", patch: { title: "Teaser cut", rate: "30000/1001", target: null } }, "Change project settings");
    expect(r.sequence).toMatchObject({ rate: "30000/1001", title: "Teaser cut" });
    expect(r.sequence.target).toBeUndefined();
    // Asset durations are frames: a new rate sends every asset again (none imported here, so an empty list).
    expect(r.media).toEqual([]);

    const again = new EngineClient(await engine(), root, { mediaPresent: async () => true, now: () => 1 });
    await again.connect();
    const p = await again.openProject(id);
    expect(p.name).toBe("Teaser cut");
    expect(p.sequence).toMatchObject({ rate: "30000/1001", audioRate: 44100, frame: { width: 1080, height: 1920 } });
  });

  it.skipIf(!OLD)("an engine from before 0.24 says the project is newer (TOMADA_MCP_OLD)", async () => {
    const mcp = new McpClient(await engine(OLD!));
    await mcp.initialize();
    await expect(mcp.callTool("project_status", { project: id })).rejects.toMatchObject({
      code: "newer_format",
      message: "This project was saved by a newer Tomada. Update to open it.",
    });
  });
});
