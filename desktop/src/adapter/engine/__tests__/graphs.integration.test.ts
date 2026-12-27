import { placeOf, type LayerAct } from "../../../domain/layerEdits";
import { graphPlace, groupsOf, isGraph } from "../../../domain/layers";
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
    // The engine says that it is one, what each layer is of it, and where it lies.
    expect(isGraph(bar().layers)).toBe(true);
    const parts = () => bar().items!.map((b) => b.label);
    expect(parts()).toEqual(expect.arrayContaining(["Axes", "Curve", "Point", "Numbers", "y = sin(x)"]));
    expect(bar().layers.every((l) => l.graph)).toBe(true);
    const first = graphPlace(bar().layers)!;
    expect(first.x).toBeGreaterThan(0);

    await edit({ do: "shift", by: 3 * fps });
    await edit({ do: "trim", edge: "end", by: -2 * fps });
    expect(bar()).toMatchObject({ start: 5 * fps, end: 13 * fps });
    expect(part("curve").start).toBe(6 * fps);
    const [x, was] = [part("formula").x, part("formula").words];
    await edit({ do: "move", dx: 100, dy: 0 });
    expect(part("formula").x).toBeCloseTo(x + 100, 3);
    expect(placeOf(bar())).toEqual({ x: expect.closeTo(first.x + 100, 3), y: expect.closeTo(first.y, 3) });

    await plot({ y: "sin(2*x)" });
    expect(part("formula").words).not.toBe(was);
    expect(bar()).toMatchObject({ start: 5 * fps, end: 13 * fps });
    // The curve is drawn anew where the graph is now: the place is in the drawing, and shows in the words.
    expect(part("formula").x).toBeCloseTo(x + 100, 3);
    expect(bar().layers.length).toBeGreaterThanOrEqual(count - 6);
    expect(placeOf(bar()).x).toBeCloseTo(first.x + 100, 3);
    // Typed in Properties, it goes just there.
    await edit({ do: "place", x: 500, y: 80 });
    expect(placeOf(bar())).toEqual({ x: expect.closeTo(500, 3), y: expect.closeTo(80, 3) });
    seq = (await client.undo(id))!.sequence;
    expect(placeOf(bar()).x).toBeCloseTo(first.x + 100, 3);

    seq = (await client.undo(id))!.sequence;
    expect(part("formula").words).toBe(was);
    await expect(plot({ y: "sin(" })).rejects.toThrow(/formula/);

    // Its numbers deleted, it is still one; its curve moved away alone, it has no one place.
    const numbers = bar().items!.find((b) => b.label === "Numbers")!.layers.map((l) => l.id);
    seq = (await client.applyEdit(id, { type: "removeLayers", ids: numbers })).sequence;
    expect([isGraph(bar().layers), parts().includes("Numbers")]).toEqual([true, false]);
    seq = (await client.applyEdit(id, { type: "layers", ids: ["wave-curve"], act: { do: "move", dx: 50, dy: 0 } })).sequence;
    expect([isGraph(bar().layers), graphPlace(bar().layers)]).toEqual([true, undefined]);
    // A person's own group with the same names in it is no graph.
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "own", ops: ["mine-axes", "mine-curve", "mine-x0"].map((name) => ({ op: "add_vector", id: name, path: "M0 0H90V90H0Z", fill: "#ffffff", group: "mine" })) });
    seq = (await client.openProject(id)).sequence;
    const mine = groupsOf(seq.layers!, fps).find((b) => b.group === "mine")!;
    expect([mine.layers.length, isGraph(mine.layers), mine.layers.some((l) => l.graph)]).toEqual([3, false, false]);
    mcp.close();
  });
});
