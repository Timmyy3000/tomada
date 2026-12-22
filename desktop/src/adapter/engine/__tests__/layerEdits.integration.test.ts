import { growAbout, moveInTime, setColor, setOpacity, setScale, setWords, trimTo, type LayerChange } from "../../../domain/layerEdits";
import { groupsOf, type LayerBar } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Text and graphics changed by hand, taken by the engine and read back as asked for. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("layers changed by hand in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("keeps each change, as one undo", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-hand-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    await fs.copyFile("../fixtures/mark.svg", `${root}/mark.svg`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Hand", folder: client.defaultFolder });

    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const asset = async (path: string, kind: string) => (await mcp.callTool<{ hash: string }>("asset_import", { project: id, path, kind })).hash;
    const [font, svg] = [await asset("font.otf", "font"), await asset("mark.svg", "svg")];
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    const rise = { base: 0, tracks: [{ amount: 1, start: "0", duration: "1/5", ease: "linear" }] };
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: head_revision,
      batch_id: "hand",
      ops: [
        { op: "add_vector", id: "line-mark", svg, x: 100, y: 100, scale: 0.5, start: "1", duration: "3" },
        { op: "set_keyframes", layer: "line-mark", property: "position", keys: [{ at: "0", value: { x: 0, y: 100 }, ease: "linear" }, { at: "1/2", value: { x: 100, y: 100 }, ease: "linear" }] },
        { op: "add_text", id: "line-we-hot-1", text: "We", font, size_px: 100, color: "#ff6a4d", x: 200, y: 300, motion: { start: "1", duration: "1/3", opacity: rise } },
        { op: "add_text", id: "line-we-2", text: "We", font, size_px: 100, color: "#ffffff", x: 200, y: 300, motion: { start: "4/3", duration: "8/3" } },
      ],
    });
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const layers = () => seq.layers!;
    const group = (): LayerBar => groupsOf(layers(), seq.fps)[0]!;
    const we = () => group().items!.find((b) => b.label !== "Mark" && b.layers.some((l) => l.kind === "text"))!;
    const edit = async (changes: LayerChange[]) => void (seq = (await client.applyEdit(id, { type: "layers", changes })).sequence);
    const first = JSON.stringify(layers());
    expect(group().layers).toHaveLength(3);

    await edit([...setWords(we(), "They")]);
    await edit(setColor(we(), "#00ff00"));
    expect(layers().map((l) => [l.words, l.color])).toEqual([[undefined, undefined], ["They", "#ff6a4d"], ["They", "#00ff00"]]);
    await edit(setOpacity(group(), 50));
    expect(layers().map((l) => l.opacity)).toEqual([50, 50, 50]);
    await edit(setScale(we(), 150));
    expect(we().layers.map((l) => l.scale)).toEqual([150, 150]);
    await edit(setScale(we(), 100));
    expect(we().layers.map((l) => l.scale ?? 100)).toEqual([100, 100]);

    // Twice as big about the frame's corner: places, sizes and the way the mark comes in.
    await edit(growAbout(group(), 2, { x: 0, y: 0 }));
    expect(layers().map((l) => [l.x, l.y, l.size ?? l.scale])).toEqual([[200, 200, undefined], [400, 600, 200], [400, 600, 200]]);

    const f = Math.round(seq.fps);
    const times = () => layers().map((l) => [l.start / f, l.end / f].map((x) => Math.round(x * 100) / 100));
    await edit(moveInTime(group(), f).changes);
    expect(times()).toEqual([[2, 5], [2, 2.33], [2.33, 5]]);
    await edit(trimTo(group(), "end", 4 * f).changes);
    await edit(trimTo(group(), "start", Math.round(1.5 * f)).changes);
    expect(times()).toEqual([[1.5, 4], [1.5, 2.33], [2.33, 4]]);

    seq = (await client.applyEdit(id, { type: "removeLayers", ids: we().layers.map((l) => l.id) })).sequence;
    expect(layers().map((l) => l.id)).toEqual(["line-mark"]);
    for (let i = 0; i < 10; i++) seq = (await client.undo(id))!.sequence;
    expect(JSON.stringify(layers())).toBe(first);
  });
});
