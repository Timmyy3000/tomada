import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* A frame in parts and every box in one answer (docs/engine-process.md, Editing by hand), where the engine can. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
  stat(p: string): Promise<{ size: number }>;
}

describe.skipIf(!BIN)("a frame taken apart for a hand (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("gives the frame without a layer, it alone, and what lies over it; or nothing, from an engine that can't", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-parts-`));
    await fs.mkdir(`${root}/preview`);
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const size = async (name: string) => (await fs.stat(`${root}/preview/${name}`)).size;
    const client = new EngineClient(await spawn(), root, {
      mediaPresent: async () => true,
      now: () => 1,
      exportEngine: spawn,
      mediaUrl: (abs: string) => abs,
      previewFolder: async () => ({ folder: "preview", files: [], remove: async () => {}, bytes: size, free: async () => null }),
    });
    await client.connect();
    const { id } = await client.createProject({ name: "Parts", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const font = (await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" })).hash;
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    const text = (name: string, x: number) => ({ op: "add_text", id: name, text: name, font, size_px: 100, color: "#ffffff", x, y: 300, start: "0", duration: "2" });
    await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "a", ops: [{ ...text("under", 100), duration: "1" }, text("mine", 500), text("over", 900)] });
    mcp.close();
    await client.openProject(id);

    const boxes = await client.layerBoxes(id, 10);
    const parts = await client.frameParts(id, ["mine"], 10);
    if (!boxes) return expect(parts).toBeNull();
    expect([...boxes.keys()].sort()).toEqual(["mine", "over", "under"]);
    const mine = boxes.get("mine")!;
    expect(mine.mid!.x).toBeGreaterThan(mine.x0);
    expect(mine.mid!.x).toBeLessThan(mine.x1);
    const [alone, above] = parts!.runs;
    expect(parts!.runs.map((r) => r.moves)).toEqual([true, false]);
    const { region } = alone!;
    // The picture is what the box is round, to a pixel or two.
    expect([region.x - mine.x0, region.y - mine.y0, region.x + region.width - mine.x1].every((d) => Math.abs(d) <= 2)).toBe(true);
    expect(above!.region.x).toBeGreaterThan(region.x + region.width);
    expect(await size(parts!.rest.split(/[\\/]/).pop()!)).toBeGreaterThan(0);
    // With one between them: each on its own, to be moved together. And nothing for what isn't on screen.
    expect((await client.frameParts(id, ["under", "over"], 10))!.runs.map((r) => r.moves)).toEqual([true, false, true]);
    expect(await client.frameParts(id, ["under"], 59)).toBeNull();
    client.close();
  });
});
