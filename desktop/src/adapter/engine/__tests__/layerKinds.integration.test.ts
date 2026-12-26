import type { LayerAct } from "../../../domain/layerEdits";
import { whatIs } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Layers that are neither text nor a drawing, as the engine makes them, and changed by hand. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("new kinds of layers in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("knows an effect on its own, and changes how it lies, when it is there and whether it shows", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-kinds-`));
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Kinds", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: head_revision,
      batch_id: "kinds",
      ops: [
        { op: "add_vector", id: "burst", effect: "sparks", start: "1", duration: "2", params: { at: { x: 0.6, y: 0.5 } } },
        { op: "set_layer", layer: "burst", blend: "add" },
        { op: "add_vector", id: "square", path: "M0 0H200V80H0Z", start: "1", duration: "2" },
      ],
    });
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const layer = (name = "burst") => seq.layers!.find((l) => l.id === name)!;
    const edit = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["burst"], act })).sequence);
    expect([whatIs(layer()), whatIs(layer("square"))]).toEqual(["Effect", "Graphic"]);
    expect(layer()).toMatchObject({ effects: [{ name: "Sparks" }], blend: "add" });
    expect(client.unsupported("blend")).toBeNull();

    await edit({ do: "blend", to: "screen" });
    expect(layer().blend).toBe("screen");
    await edit({ do: "blend", to: "normal" });
    expect(layer().blend).toBeUndefined();
    await edit({ do: "shift", by: seq.fps });
    expect(layer()).toMatchObject({ start: 2 * seq.fps, end: 4 * seq.fps });
    await edit({ do: "opacity", to: 40 });
    expect(layer().opacity).toBe(40);
    seq = (await client.applyEdit(id, { type: "layerState", ids: ["burst"], patch: { hidden: true } })).sequence;
    expect(layer().hidden).toBe(true);
    seq = (await client.applyEdit(id, { type: "removeLayers", ids: ["burst"] })).sequence;
    expect(seq.layers!.map((l) => l.id)).toEqual(["square"]);
  });
});
