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

  it("knows which clip a label follows, and moves and lets go of it by hand", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const { execFileSync } = await nodeModule<{ execFileSync(cmd: string, args: string[], options: object): unknown }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-follow-`));
    // A patterned card that goes from left to right, 70 pixels a second.
    const card = ["-f", "lavfi", "-i", "color=0x406080:s=320x180:r=30:d=2,format=gbrp", "-f", "lavfi", "-i", "testsrc=s=64x64:r=1:d=1,format=gbrp"];
    execFileSync("ffmpeg", ["-hide_banner", "-nostdin", "-v", "error", "-y", ...card, "-filter_complex", "[0][1]overlay=x='20+70*t':y='40':format=gbrp:eof_action=repeat,format=yuv420p", "-c:v", "libx264", "-qp", "0", "card.mp4"], { cwd: root });
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Follow", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { hash } = await mcp.callTool<{ hash: string }>("media_import", { project: id, path: "card.mp4" });
    const status = () => mcp.callTool<{ head_revision: number; state: { canvas: { width: number; height: number } } }>("project_status", { project: id, detail: "full" });
    const change = async (batch_id: string, ops: object[]) => void (await mcp.callTool("edit_apply", { project: id, expected_revision: (await status()).head_revision, batch_id, ops }));
    const { width, height } = (await status()).state.canvas;
    await change("place", [
      { op: "add_clip", id: "card", media: hash, stream: "video", track: 0, start: "0", source_in: "0", duration: "2" },
      { op: "add_vector", id: "label", path: "M0 0H30V10H0Z", x: 100, y: 100, start: "0", duration: "2" },
    ]);
    // The middle of the card at the start, as the canvas shows it.
    await change("follow", [{ op: "set_layer", layer: "label", follow: { clip: "card", x: (width * 52) / 320, y: (height * 72) / 180, at: "0" } }]);
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const layer = () => seq.layers!.find((l) => l.id === "label")!;
    expect(whatIs(layer())).toBe("Graphic");
    expect(layer().follows).toBe("card");
    const path = layer().path!;
    // It goes along to the right: 140 of the video's 320 pixels in the two seconds.
    expect(path.length).toBeGreaterThan(1);
    expect((path.at(-1)!.x - path[0]!.x) / width).toBeCloseTo(140 / 320, 1);
    // Moved by hand it keeps the way it goes.
    seq = (await client.applyEdit(id, { type: "layers", ids: ["label"], act: { do: "move", dx: 25, dy: 0 } })).sequence;
    expect(layer().path!.map((k, i) => Math.round(k.x - path[i]!.x))).toEqual(path.map(() => 25));
    expect(layer().follows).toBe("card");
  });
});
