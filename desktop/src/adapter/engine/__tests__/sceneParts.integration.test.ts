import type { PartSet } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Videos on surfaces and materials of models in a 3D scene, as the engine has them, changed by hand. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<void>;
  writeFile(path: string, data: Uint8Array): Promise<void>;
  realpath(p: string): Promise<string>;
}

/** A model of one triangle in two materials, the second without a name. */
function model(): Uint8Array {
  const corners = new Uint8Array(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]).buffer);
  const part = (material: number) => ({ attributes: { POSITION: 0 }, material });
  const json = JSON.stringify({
    asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }], meshes: [{ primitives: [part(0), part(1)] }],
    materials: [{ name: "Body", pbrMetallicRoughness: { baseColorFactor: [1, 0, 0, 1] } }, { pbrMetallicRoughness: { baseColorFactor: [0, 0, 1, 1] } }],
    accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] }], bufferViews: [{ buffer: 0, byteLength: 36 }], buffers: [{ byteLength: 36 }],
  });
  const text = new TextEncoder().encode(json.padEnd(Math.ceil(json.length / 4) * 4));
  const out = new Uint8Array(12 + 8 + text.length + 8 + 36);
  const at = new DataView(out.buffer);
  [0x46546c67, 2, out.length, text.length, 0x4e4f534a].forEach((v, i) => at.setUint32(i * 4, v, true));
  out.set(text, 20);
  at.setUint32(20 + text.length, 36, true);
  at.setUint32(24 + text.length, 0x004e4942, true);
  out.set(corners, 28 + text.length);
  return out;
}

describe.skipIf(!BIN)("things in a 3D scene (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("puts another video on a surface and other colours on a model, one step each", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-parts-`));
    await fs.mkdir(`${root}/media`);
    await Promise.all([makeClip(`${root}/media/long.mp4`, 3), makeClip(`${root}/media/short.mp4`, 1), fs.writeFile(`${root}/thing.glb`, model())]);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1, exportEngine: async () => {
      const own = await spawnEngine(BIN!, root);
      procs.push(own);
      return own;
    } });
    await client.connect();
    const { id } = await client.createProject({ name: "Parts", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const [long, short, thing] = await Promise.all([
      mcp.callTool<{ hash: string }>("media_import", { project: id, path: "media/long.mp4" }),
      mcp.callTool<{ hash: string }>("media_import", { project: id, path: "media/short.mp4" }),
      mcp.callTool<{ hash: string; materials: string[] }>("asset_import", { project: id, path: "thing.glb", kind: "model" }),
    ]);
    expect(thing.materials).toEqual(["Body", "material-1"]);
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "parts", ops: [
      { op: "set_scene", layer: "ad", scene: { parts: { screen: { shape: "box", size: [1.6, 0.9, 0.05], video: { media: long.hash, from: 2, end: "loop" } }, thing: { model: thing.hash } } } },
      { op: "set_layer", layer: "ad", start: 0, duration: 2 },
    ] });
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const part = (name: string) => seq.layers![0]!.parts!.find((p) => p.id === name)!;
    const set = async (name: string, to: PartSet) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["ad"], act: { do: "part", part: name, set: to } })).sequence);
    expect(part("screen")).toMatchObject({ video: long.hash, from: 2, covered: true, color: "#dadada" });
    expect(seq.layers![0]!.shows).toEqual([long.hash]);
    expect((await client.sceneMaterials(id, "ad")).get("thing")).toEqual([{ name: "Body", color: "#ff0000" }, { name: "material-1", color: "#0000ff" }]);

    // It is over before the second the other began with.
    await expect(set("screen", { video: short.hash })).rejects.toThrow();
    await set("screen", { video: short.hash, again: true });
    expect(part("screen")).toMatchObject({ video: short.hash, from: 0 });
    await set("screen", { color: "#112233" });
    await set("thing", { material: "material-1", color: "#00ff00" });
    expect(part("thing")).toMatchObject({ painted: { "material-1": "#00ff00" } });
    expect(part("thing").color).toBeUndefined();
    // The file's own stay what they are.
    expect((await client.sceneMaterials(id, "ad")).get("thing")![1]!.color).toBe("#0000ff");
    seq = (await client.undo(id))!.sequence;
    expect(part("thing").painted).toBeUndefined();
    expect(part("screen").color).toBe("#112233");
  });
});
