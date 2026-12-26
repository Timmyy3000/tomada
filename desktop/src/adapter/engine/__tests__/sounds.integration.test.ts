import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Sounds the engine makes itself (docs/sounds.md): clips whose media is no file. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("made sounds in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  async function film(ops: object[]) {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-sounds-`));
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Sounds", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "sounds", ops });
    mcp.close();
    return { client, id, project: await client.openProject(id) };
  }

  it("shows a film with one: it is no file nobody has heard of", async () => {
    const { client, id } = await film([{ op: "set_sound", id: "hit", sound: "impact", track: 0, start: 1 }]);
    expect(client.livePicture(id)).not.toBeNull();
  });
});
