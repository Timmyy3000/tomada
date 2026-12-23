import type { LayerAct } from "../../../domain/layerEdits";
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
    const edit = async (bar: LayerBar, act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: bar.layers.map((l) => l.id), act })).sequence);
    const first = JSON.stringify(layers());
    expect(group().layers).toHaveLength(3);

    await edit(we(), { do: "words", words: "They" });
    await edit(we(), { do: "color", color: "#00ff00" });
    expect(layers().map((l) => [l.words, l.color])).toEqual([[undefined, undefined], ["They", "#ff6a4d"], ["They", "#00ff00"]]);
    await edit(group(), { do: "opacity", to: 50 });
    expect(layers().map((l) => l.opacity)).toEqual([50, 50, 50]);
    await edit(we(), { do: "scale", to: 150 });
    expect(we().layers.map((l) => l.scale)).toEqual([150, 150]);
    await edit(we(), { do: "scale", to: 100 });
    expect(we().layers.map((l) => l.scale ?? 100)).toEqual([100, 100]);
    await edit(we(), { do: "turn", by: 30 });
    expect(we().layers.map((l) => l.turn)).toEqual([30, 30]);

    // Twice as big about its place: places, sizes and the way the mark comes in.
    await edit(group(), { do: "grow", by: 2, about: { x: 0, y: 0 } });
    expect(layers().map((l) => [l.x, l.y, l.size ?? l.scale])).toEqual([[100, 100, undefined], [300, 500, 200], [300, 500, 200]]);

    const f = Math.round(seq.fps);
    const times = () => layers().map((l) => [l.start / f, l.end / f].map((x) => Math.round(x * 100) / 100));
    await edit(group(), { do: "shift", by: f });
    expect(times()).toEqual([[2, 5], [2, 2.33], [2.33, 5]]);
    await edit(group(), { do: "trim", edge: "end", by: -f });
    // The word's orange goes with its start.
    await edit(group(), { do: "trim", edge: "start", by: -Math.round(f / 2) });
    expect(times()).toEqual([[1.5, 4], [1.5, 1.83], [1.83, 4]]);
    // Shorter than it takes to come in: that is squeezed, in keys and in motion.
    await edit(group(), { do: "trim", edge: "end", by: -(group().end - group().start) + 6 });
    expect(layers()[0]!.end - layers()[0]!.start).toBe(6);
    // Back to the first frame, though a third of a second isn't a whole one everywhere.
    await edit(group(), { do: "shift", by: -999 });
    expect(group().start).toBe(0);

    seq = (await client.applyEdit(id, { type: "removeLayers", ids: we().layers.map((l) => l.id) })).sequence;
    expect(layers().map((l) => l.id)).toEqual(["line-mark"]);
    for (let i = 0; i < 13; i++) seq = (await client.undo(id))!.sequence;
    expect(JSON.stringify(layers())).toBe(first);
  });

  it("doesn't place what a moving group carries, and says when a group hides or locks it", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-group-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const t = await spawnEngine(BIN!, root);
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t, t2);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Group", folder: client.defaultFolder });
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { hash: font } = await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" });
    let batch = 0;
    const agent = async (...ops: object[]) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: `g${++batch}`, ops });
      return (await client.openProject(id)).sequence.layers!;
    };
    const text = (name: string, group?: string) => ({ op: "add_text", id: name, text: name, font, size_px: 60, color: "#ffffff", x: 100, y: 100, start: "1", duration: "2", ...(group ? { group } : {}) });
    const scale = (group: string, keys: object[]) => ({ op: "set_group", group, keyframes: [{ property: "scale", keys }] });
    // Twice as big: 100 px in the picture is 50 px of the word's own. "pages" only begins like "page".
    const carried = await agent(text("inside", "page/card"), text("beside", "pages"), text("alone"), scale("page", [{ at: "0", value: 2 }]));
    expect(carried.map((l) => [l.id, l.carried])).toEqual([["inside", { page: "moves" }], ["beside", undefined], ["alone", undefined]]);
    const edit = (layer: string, act: LayerAct) => client.applyEdit(id, { type: "layers", ids: [layer], act });
    const placing: LayerAct[] = [{ do: "move", dx: 100, dy: 0 }, { do: "place", x: 5 }, { do: "size", size: 90 }, { do: "grow", by: 2, about: { x: 0, y: 0 } }, { do: "scale", to: 150 }, { do: "turn", by: 30 }, { do: "shift", by: 10 }];
    for (const act of placing) await expect(edit("inside", act), act.do).rejects.toThrow("It moves with its group. Ask the agent to change it.");
    await edit("beside", { do: "move", dx: 100, dy: 0 });
    await edit("inside", { do: "words", words: "said" });
    const after = (await edit("inside", { do: "color", color: "#00ff00" })).sequence.layers!;
    expect(after.map((l) => [l.words, l.color, l.x])).toEqual([["said", "#00ff00", 100], ["beside", "#ffffff", 200], ["alone", "#ffffff", 100]]);

    // One that only fades it leaves it where it is, but at its time.
    const fade = [{ at: "1", value: 0 }, { at: "2", value: 1 }];
    expect((await agent({ op: "set_group", group: "page", keyframes: [{ property: "scale", keys: [] }, { property: "opacity", keys: fade }] }))[0]!.carried).toEqual({ page: "fades" });
    await edit("inside", { do: "move", dx: 10, dy: 0 });
    await expect(edit("inside", { do: "shift", by: 10 })).rejects.toThrow("It fades with its group. Ask the agent to move it in time.");

    // At rest again it is where its own numbers say.
    expect((await agent({ op: "set_group", group: "page", keyframes: [{ property: "opacity", keys: [] }] }))[0]!.carried).toBeUndefined();
    await edit("inside", { do: "move", dx: 10, dy: 0 });

    expect((await agent({ op: "set_group", group: "page", hidden: true })).map((l) => !!l.hidden)).toEqual([true, false, false]);
    await expect(client.applyEdit(id, { type: "layerState", ids: ["inside"], patch: { hidden: false } })).rejects.toThrow("It’s hidden with the group page. Show the group instead.");
    expect((await agent({ op: "set_group", group: "page", hidden: false, locked: true })).map((l) => [!!l.hidden, !!l.locked])).toEqual([[false, true], [false, false], [false, false]]);
    mcp.close();
  });
});
