import type { LayerAct } from "../../../domain/layerEdits";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Moments as the engine keeps them, and what the app's own edits do to what hangs on one. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("moments in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("shows what hangs on them, and keeps it there when a hand moves it", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-moments-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Moments", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { hash: font } = await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" });
    const change = async (ops: object[]) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: `m${head_revision}`, ops });
      seq = (await client.openProject(id)).sequence;
    };
    let seq = (await client.openProject(id)).sequence;
    const fps = seq.fps;
    const layer = () => seq.layers!.find((l) => l.id === "headline")!;
    const edit = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["headline"], act })).sequence);

    await change([
      { op: "set_moment", id: "boom", at: "2" },
      { op: "add_text", id: "headline", text: "Now", font, size_px: 100, color: "#ffffff", x: 200, y: 300, duration: "4", start: { moment: "boom" } },
      { op: "set_keyframes", layer: "headline", property: "opacity", keys: [{ at: "0", value: 0 }, { at: { moment: "boom", offset: "1/2" }, value: 1 }] },
      { op: "set_keyframes", layer: "headline", property: "position", keys: [{ at: "0", value: { x: 0, y: 300 } }, { at: { moment: "boom", offset: "1/2" }, value: { x: 200, y: 300 } }] },
    ]);
    expect(seq.moments).toEqual([{ id: "boom", at: 2 * fps }]);
    expect(layer()).toMatchObject({ start: 2 * fps, startsOn: { moment: "boom", by: 0 }, tied: [{ at: 2.5 * fps, moment: "boom" }] });

    // Moved in the picture: its position keys are written anew, and still hang on it.
    await edit({ do: "move", dx: 30, dy: 0 });
    expect(layer()).toMatchObject({ x: 230, tied: [{ at: 2.5 * fps, moment: "boom" }] });
    // A second later by hand: on its moment, at that distance, and what it does with it.
    await edit({ do: "shift", by: fps });
    expect(layer()).toMatchObject({ start: 3 * fps, startsOn: { moment: "boom", by: fps }, tied: [{ at: 3.5 * fps, moment: "boom" }] });

    // The moment goes elsewhere, and all of it goes along.
    await change([{ op: "set_moment", id: "boom", at: "4" }]);
    expect(seq.moments).toEqual([{ id: "boom", at: 4 * fps }]);
    expect(layer()).toMatchObject({ start: 5 * fps, tied: [{ at: 5.5 * fps, moment: "boom" }] });
    // By hand on the ruler it is the same.
    seq = (await client.applyEdit(id, { type: "moveMoments", ids: ["boom"], at: 2 * fps + 7 })).sequence;
    expect(seq.moments).toEqual([{ id: "boom", at: 2 * fps + 7 }]);
    expect(layer()).toMatchObject({ start: 3 * fps + 7, tied: [{ at: 3.5 * fps + 7, moment: "boom" }] });
    seq = (await client.applyEdit(id, { type: "moveMoments", ids: ["boom"], at: 4 * fps })).sequence;
    expect(layer()).toMatchObject({ start: 5 * fps, tied: [{ at: 5.5 * fps, moment: "boom" }] });
    // Begins half a second later: its way in goes along.
    await edit({ do: "trim", edge: "start", by: fps / 2 });
    expect(layer()).toMatchObject({ start: 5.5 * fps, end: 9 * fps, tied: [{ at: 6 * fps, moment: "boom" }] });

    // In a group, with another layer elsewhere on the same moment: the group moves, the moment and the other one stay.
    await change([
      { op: "add_text", id: "other", text: "There", font, size_px: 60, color: "#ffffff", x: 0, y: 0, duration: "1", start: { moment: "boom" } },
      { op: "set_layer", layer: "headline", group: "Title" },
    ]);
    seq = (await client.applyEdit(id, { type: "layers", ids: ["headline"], group: "Title", act: { do: "shift", by: fps } })).sequence;
    expect(seq.moments).toEqual([{ id: "boom", at: 4 * fps }]);
    expect(layer()).toMatchObject({ start: 6.5 * fps, tied: [{ at: 7 * fps, moment: "boom" }] });
    expect(seq.layers!.find((l) => l.id === "other")!.start).toBe(4 * fps);
    // With all that hangs on it in the group, the moment goes along.
    await change([{ op: "remove_layer", id: "other" }]);
    seq = (await client.applyEdit(id, { type: "layers", ids: ["headline"], group: "Title", act: { do: "shift", by: -fps } })).sequence;
    expect(seq.moments).toEqual([{ id: "boom", at: 3 * fps }]);
    expect(layer()).toMatchObject({ start: 5.5 * fps, tied: [{ at: 6 * fps, moment: "boom" }] });

    // The group's own fade hangs on it too, and something elsewhere: its start is trimmed, then all of it moves.
    await change([
      { op: "add_text", id: "other", text: "There", font, size_px: 60, color: "#ffffff", x: 0, y: 0, duration: "1", start: { moment: "boom" } },
      { op: "set_group", group: "Title", keyframes: [{ property: "opacity", keys: [{ at: { moment: "boom", offset: "4" }, value: 1 }, { at: { moment: "boom", offset: "5" }, value: 0 }] }] },
    ]);
    const group = () => seq.layerGroups!.find((g) => g.path === "Title")!;
    expect(group().tied).toEqual([{ at: 7 * fps, moment: "boom" }, { at: 8 * fps, moment: "boom" }]);
    const all = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["headline"], group: "Title", act })).sequence);
    await all({ do: "trim", edge: "start", by: fps / 2 });
    expect(layer()).toMatchObject({ start: 6 * fps, tied: [{ at: 6.5 * fps, moment: "boom" }] });
    await all({ do: "shift", by: fps });
    expect(layer()).toMatchObject({ start: 7 * fps, tied: [{ at: 7.5 * fps, moment: "boom" }] });
    expect(group().tied).toEqual([{ at: 8 * fps, moment: "boom" }, { at: 9 * fps, moment: "boom" }]);
    expect(seq.moments).toEqual([{ id: "boom", at: 3 * fps }]);

    await change([{ op: "remove_moment", id: "boom" }]);
    expect(seq.moments).toBeUndefined();
    expect(layer().startsOn).toBeUndefined();
    expect(layer().start).toBe(7 * fps);

    // Another ends on a moment, half a second before it.
    await change([
      { op: "set_moment", id: "word", at: "12" },
      { op: "add_text", id: "hint", text: "Wait", font, size_px: 60, color: "#ffffff", x: 0, y: 0, start: "9", end: { moment: "word", offset: "-1/2" } },
    ]);
    const hint = () => seq.layers!.find((l) => l.id === "hint")!;
    const by = async (act: LayerAct, whole?: string) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["hint"], ...(whole ? { group: whole } : {}), act })).sequence);
    const mark = async (at: number) => void (seq = (await client.applyEdit(id, { type: "moveMoments", ids: ["word"], at })).sequence);
    expect(hint()).toMatchObject({ start: 9 * fps, end: 11.5 * fps, endsOn: { moment: "word", by: -fps / 2 } });
    // The moment takes the end along, and the start stays.
    await mark(13 * fps);
    expect(hint()).toMatchObject({ start: 9 * fps, end: 12.5 * fps });
    // Moved whole it stays as long as it was, and its end hangs there.
    await by({ do: "shift", by: fps });
    expect(hint()).toMatchObject({ start: 10 * fps, end: 13.5 * fps, endsOn: { moment: "word", by: fps / 2 } });
    // Trimmed at its start the end stays, and at its end it hangs at the new distance.
    await by({ do: "trim", edge: "start", by: fps });
    expect(hint()).toMatchObject({ start: 11 * fps, end: 13.5 * fps, endsOn: { moment: "word", by: fps / 2 } });
    await by({ do: "trim", edge: "end", by: -fps / 2 });
    expect(hint()).toMatchObject({ start: 11 * fps, end: 13 * fps, endsOn: { moment: "word", by: 0 } });
    // With a moment before its start it stays as long as it was, and comes back.
    await mark(10 * fps);
    expect(hint()).toMatchObject({ start: 11 * fps, end: 13 * fps });
    await mark(14 * fps);
    expect(hint()).toMatchObject({ start: 11 * fps, end: 14 * fps });

    // In a group that moves without the moment, all of it moves too.
    await change([
      { op: "add_text", id: "stays", text: "There", font, size_px: 60, color: "#ffffff", x: 0, y: 0, duration: "1", start: { moment: "word" } },
      { op: "set_layer", layer: "hint", group: "Card" },
    ]);
    await by({ do: "shift", by: fps }, "Card");
    expect(seq.moments).toEqual([{ id: "word", at: 14 * fps }]);
    expect(hint()).toMatchObject({ start: 12 * fps, end: 15 * fps, endsOn: { moment: "word", by: fps } });
    // Alone on it, the moment goes along, and the distance is the same.
    await change([{ op: "remove_layer", id: "stays" }]);
    await by({ do: "shift", by: -fps }, "Card");
    expect(seq.moments).toEqual([{ id: "word", at: 13 * fps }]);
    expect(hint()).toMatchObject({ start: 11 * fps, end: 14 * fps, endsOn: { moment: "word", by: fps } });
    // Taken off it, it is as long as before, and stays when the moment goes.
    await change([{ op: "set_layer", layer: "hint", end_on: null }]);
    expect(hint().endsOn).toBeUndefined();
    await mark(20 * fps);
    expect(hint()).toMatchObject({ start: 11 * fps, end: 14 * fps });
    mcp.close();
  });
});
