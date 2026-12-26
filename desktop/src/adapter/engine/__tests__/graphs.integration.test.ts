import type { LayerAct } from "../../../domain/layerEdits";
import { groupsOf } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* A graph from a formula (docs/plots.md) is ordinary layers in one group: what a hand does to it, and the formula changed after that. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("graphs in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("is one bar, goes as one, and stays where a hand put it when its formula changes", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-graphs-`));
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Graphs", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    // As the app does while it is open: an agent's edit then is no new opening, where Undo would stop.
    client.showing(id);
    let seq = (await client.openProject(id)).sequence;
    const { fps } = seq;
    const plot = async (more: object) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: `g${head_revision}`, ops: [{ op: "set_plot", group: "wave", ...more }] });
      seq = (await client.openProject(id)).sequence;
    };
    const bar = () => groupsOf(seq.layers!, fps)[0]!;
    const edit = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: bar().layers.map((l) => l.id), group: "wave", act })).sequence);
    const part = (name: string) => seq.layers!.find((l) => l.id === `wave-${name}`)!;

    await plot({ y: "sin(x)", start: 2, draw: 4, duration: 10 });
    expect(groupsOf(seq.layers!, fps)).toHaveLength(1);
    expect(bar()).toMatchObject({ group: "wave", start: 2 * fps, end: 12 * fps });
    const count = bar().layers.length;

    await edit({ do: "shift", by: 3 * fps });
    await edit({ do: "trim", edge: "end", by: -2 * fps });
    expect(bar()).toMatchObject({ start: 5 * fps, end: 13 * fps });
    expect(part("curve").start).toBe(6 * fps);
    const [x, was] = [part("formula").x, part("formula").words];
    await edit({ do: "move", dx: 100, dy: 0 });
    expect(part("formula").x).toBeCloseTo(x + 100, 3);

    await plot({ y: "sin(2*x)" });
    expect(part("formula").words).not.toBe(was);
    expect(bar()).toMatchObject({ start: 5 * fps, end: 13 * fps });
    // The curve is drawn anew where the graph is now: the place is in the drawing, and shows in the words.
    expect(part("formula").x).toBeCloseTo(x + 100, 3);
    expect(bar().layers.length).toBeGreaterThanOrEqual(count - 6);

    seq = (await client.undo(id))!.sequence;
    expect(part("formula").words).toBe(was);
    await expect(plot({ y: "sin(" })).rejects.toThrow(/formula/);
    mcp.close();
  });
});
