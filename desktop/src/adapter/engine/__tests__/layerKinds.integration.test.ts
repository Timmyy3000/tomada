import type { LayerAct } from "../../../domain/layerEdits";
import { whatIs } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Layers that are neither text nor a drawing, as the engine makes them, and changed by hand. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  writeFile(path: string, text: string): Promise<void>;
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
      { op: "add_vector", id: "sign", path: "M0 0H60V20H0Z", x: 200, y: 200, start: "0", duration: "2", group: "Sign" },
      { op: "add_vector", id: "sign-2", path: "M0 0H60V20H0Z", x: 200, y: 240, start: "0", duration: "2", group: "Sign" },
    ]);
    // The middle of the card at the start, as the canvas shows it.
    const point = { clip: "card", x: (width * 52) / 320, y: (height * 72) / 180, at: "0" };
    await change("follow", [{ op: "set_layer", layer: "label", follow: point }]);
    await change("follow-group", [{ op: "set_group", group: "Sign", follow: point }]);
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const layer = () => seq.layers!.find((l) => l.id === "label")!;
    expect(whatIs(layer())).toBe("Graphic");
    expect(layer().follows).toBe("card");
    const path = layer().path!;
    // It goes along to the right: 140 of the video's 320 pixels in the two seconds.
    expect(path.length).toBeGreaterThan(1);
    expect((path.at(-1)!.x - path[0]!.x) / width).toBeCloseTo(140 / 320, 1);
    // A group is stuck to it as one: the keys are the group's own.
    const sign = seq.layerGroups!.find((g) => g.path === "Sign")!;
    expect(sign.follows).toBe("card");
    expect(sign.keyframes!.find((l) => l.property === "position")!.keys.length).toBeGreaterThan(1);
    // Moved by hand it keeps the way it goes.
    seq = (await client.applyEdit(id, { type: "layers", ids: ["label"], act: { do: "move", dx: 25, dy: 0 } })).sequence;
    expect(layer().path!.map((k, i) => Math.round(k.x - path[i]!.x))).toEqual(path.map(() => 25));
    expect(layer().follows).toBe("card");
  });

  it("has a label held in a 3D scene where the camera shows it, moves it by no hand, and lets go of it", async () => {
    const fs = await nodeModule<Fs & { mkdir(p: string): Promise<unknown> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-held-`));
    await fs.mkdir(`${root}/preview`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1, exportEngine: spawn, mediaUrl: (abs: string) => abs, previewFolder: async () => ({ folder: "preview", files: [], remove: async () => {}, bytes: async () => 1, free: async () => null }) });
    await client.connect();
    const { id } = await client.createProject({ name: "Held", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const label = (name: string, more = {}) => ({ op: "add_vector", id: name, path: "M0 0H100V40H0Z", fill: "#ff0000", x: 300, y: 200, start: "0", duration: "2", ...more });
    const follow = (at: number[]) => ({ scene: "room", at });
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: 0,
      batch_id: "room",
      ops: [
        { op: "set_scene", layer: "room", scene: { camera: { eye: [0, 0, 10], at: [0, 0, 0], fov: 30 }, parts: { far: { shape: "ball", size: [0.01, 0.01, 0.01], at: [0, 0, -50] } } } },
        { op: "set_layer", layer: "room", start: "0", duration: "2" },
        { op: "set_keyframes", layer: "room", property: "scene", param: "camera.eye", keys: [{ at: "0", value: [0, 0, 10] }, { at: "1", value: [0, 0, 5], ease: "linear" }] },
        label("price"),
        label("passed"),
        label("sign", { group: "Sign" }),
        label("sign-2", { group: "Sign", y: 260 }),
      ],
    });
    await mcp.callTool("edit_apply", { project: id, expected_revision: 1, batch_id: "hold", ops: [{ op: "set_layer", layer: "price", follow: follow([1, 0.5, 0]) }, { op: "set_layer", layer: "passed", follow: follow([0, 0, 6]) }, { op: "set_group", group: "Sign", follow: follow([-1, 0, 0]) }] });
    let seq = (await client.openProject(id)).sequence;
    const layer = (name: string) => seq.layers!.find((l) => l.id === name)!;
    expect(["price", "sign"].map((n) => layer(n).holds)).toEqual([{ scene: "room" }, { scene: "room", group: "Sign" }]);
    expect(seq.layerGroups!.find((g) => g.path === "Sign")!.holds).toEqual({ scene: "room" });

    // The box is round what is drawn, near and far, also when one jumps back.
    const { width, height } = seq.frame;
    for (const frame of [0, 15, 30, 0]) {
      const box = (await client.layerBoxes(id, frame))!.get("price")!;
      const { region } = await mcp.callTool<{ region: { x0: number; y0: number; x1: number; y1: number } }>("render_png", { project: id, frame, output: "preview/one.png", overwrite: true, only: [{ layer: "price" }] });
      expect([box.x0 - region.x0, box.y0 - region.y0, box.x1 - region.x1, box.y1 - region.y1].every((d) => Math.abs(d) <= 2), `${frame}: ${JSON.stringify([box, region])}`).toBe(true);
      const one = height / 2 / Math.tan(Math.PI / 12) / (10 - Math.min(frame / seq.fps, 1) * 5);
      expect([(box.x0 + box.x1) / 2, (box.y0 + box.y1) / 2].map(Math.round)).toEqual([width / 2 + one, height / 2 - one / 2].map(Math.round));
    }
    // The camera has gone by this one: nothing is left of it, and no box.
    expect((await client.layerBoxes(id, 15))!.has("passed")).toBe(true);
    expect((await client.layerBoxes(id, 29))!.has("passed")).toBe(false);

    const edit = async (ids: string[], act: LayerAct, group?: string) => void (seq = (await client.applyEdit(id, { type: "layers", ids, ...(group ? { group } : {}), act })).sequence);
    await expect(edit(["price"], { do: "place", x: 500 })).rejects.toThrow("held at a point in a 3D scene");
    await expect(edit(["sign", "sign-2"], { do: "move", dx: 10, dy: 0 }, "Sign")).rejects.toThrow("held at a point in a 3D scene");
    // Half as large again it is still at its point.
    const middle = async () => {
      const b = (await client.layerBoxes(id, 15))!.get("price")!;
      return { x: (b.x0 + b.x1) / 2, y: (b.y0 + b.y1) / 2, wide: b.x1 - b.x0 };
    };
    const was = await middle();
    await edit(["price"], { do: "scale", to: 150 });
    const now = await middle();
    expect([Math.abs(now.x - was.x) < 1, Math.abs(now.y - was.y) < 1, Math.round((now.wide / was.wide) * 10)]).toEqual([true, true, 15]);
    expect(layer("price").holds).toEqual({ scene: "room" });
    // The scene can't go alone.
    await expect(client.applyEdit(id, { type: "removeLayers", ids: ["room"] })).rejects.toThrow(/holds? on to a point of "room"/);
    // Let go, each is where its own numbers say.
    await edit(["price"], { do: "letGo" });
    expect(layer("price").holds).toBeUndefined();
    expect(Math.round((await middle()).x)).toBe(350);
    await edit(["sign", "sign-2"], { do: "letGo" }, "Sign");
    expect([layer("sign").holds, seq.layerGroups?.find((g) => g.path === "Sign")?.holds]).toEqual([undefined, undefined]);
    mcp.close();
  });

  it("knows a 3D scene and what is in it, and changes by hand what can be", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-scene-`));
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Scene", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const change = async (batch_id: string, ops: object[]) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id, ops });
      seq = (await client.openProject(id)).sequence;
    };
    let seq = (await client.openProject(id)).sequence;
    const layer = () => seq.layers!.find((l) => l.id === "product")!;
    const edit = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["product"], act })).sequence);

    await change("scene", [
      { op: "set_moment", id: "boom", at: "2" },
      { op: "set_scene", layer: "product", scene: { ground: { kind: "shadow" }, parts: { cup: { profile: [[0, 0], [0.4, 0], [0.5, 1]], color: "#f3efe6" }, box: { shape: "box", size: [1, 1, 1] } } } },
      { op: "set_layer", layer: "product", start: "1", duration: "4" },
      { op: "set_keyframes", layer: "product", property: "scene", param: "light.turn", keys: [{ at: "0", value: -40 }, { at: "4", value: 40 }] },
      { op: "set_keyframes", layer: "product", property: "scene", param: "cup.turn", keys: [{ at: "0", value: [0, 0, 0] }, { at: { moment: "boom" }, value: [0, 180, 0] }] },
    ]);
    const fps = seq.fps;
    expect(layer()).toMatchObject({ kind: "scene", what: "3D scene", start: fps, end: 5 * fps, opacity: 100, parts: [{ name: "Box", what: "Box" }, { name: "Cup", what: "Shape" }], tied: [{ at: 2 * fps, moment: "boom" }] });

    // Half a second shorter at its end: only what the light does at the end goes along, on its own lane.
    await edit({ do: "trim", edge: "end", by: -fps / 2 });
    expect(layer()).toMatchObject({ start: fps, end: 4.5 * fps, tied: [{ at: 2 * fps, moment: "boom" }] });
    expect(layer().animation!.map((a) => a.what).sort()).toEqual(["Cup turn, 2 keyframes", "Light turn, 2 keyframes"]);
    await edit({ do: "shift", by: fps });
    expect(layer()).toMatchObject({ start: 2 * fps, tied: [{ at: 3 * fps, moment: "boom" }] });
    await edit({ do: "opacity", to: 40 });
    expect(layer().opacity).toBe(40);
    await edit({ do: "opacity", to: 100 });
    expect(layer().opacity).toBe(100);
    await edit({ do: "blend", to: "screen" });
    expect(layer().blend).toBe("screen");

    const before = layer().inside;
    await change("blue", [{ op: "set_scene", layer: "product", scene: { parts: { cup: { color: "#1d4ed8" } } } }]);
    expect(layer().inside).not.toBe(before);
    mcp.close();
    seq = (await client.applyEdit(id, { type: "removeLayers", ids: ["product"] })).sequence;
    expect(seq.layers).toBeUndefined();
  });

  it("knows a character, and leaves its joints and poses alone when a hand changes the whole of it", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-character-`));
    await fs.writeFile(`${root}/pip.svg`, '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 300"><path id="body" d="M60 80H140V220H60Z" fill="#e2703a"/><path id="arm" d="M135 90H155V170H135Z" fill="#b5532a"/><path id="mouth" d="M85 110H115V116H85Z" fill="#402010"/></svg>');
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Character", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { hash } = await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "pip.svg", kind: "svg" });
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: head_revision,
      batch_id: "pip",
      ops: [
        { op: "set_moment", id: "hello", at: "2" },
        { op: "add_vector", id: "pip", svg: hash, x: 860, y: 500, scale: 1.5, start: "0", duration: "6" },
        { op: "set_figure", layer: "pip", parts: { arm: { pivot: { x: 145, y: 95 } }, mouth: { shapes: { open: "M85 105H115V121H85Z" } } }, poses: { up: { arm: { rotation: -150 } } } },
        { op: "set_keyframes", layer: "pip", part: "arm", property: "pose", keys: [{ at: "0", value: "rest" }, { at: "1/2", value: "up" }, { at: "1", value: "rest" }] },
        { op: "set_keyframes", layer: "pip", part: "mouth", property: "shape", keys: [{ at: { moment: "hello" }, value: "open" }, { at: { moment: "hello", offset: "1/5" }, value: "rest" }] },
        { op: "set_keyframes", layer: "pip", part: "mouth", property: "scale", keys: [{ at: "0", value: 1 }, { at: "1/10", value: 0.5 }, { at: "1/5", value: 1 }] },
      ],
    });
    mcp.close();

    let seq = (await client.openProject(id)).sequence;
    const layer = () => seq.layers!.find((l) => l.id === "pip")!;
    const edit = async (act: LayerAct) => void (seq = (await client.applyEdit(id, { type: "layers", ids: ["pip"], act })).sequence);
    const fps = seq.fps;
    const animation = () => layer().animation!.map((a) => `${a.what} from ${a.at / fps}`).sort();
    const does = (by = 0) => [`Arm pose, 3 keyframes from ${by}`, `Mouth scale, 3 keyframes from ${by}`, `Mouth shape, 2 keyframes from ${by + 2}`];
    const syllable = (by = 0) => [{ at: (by + 2) * fps, moment: "hello" }, { at: Math.round((by + 2.2) * fps), moment: "hello" }];
    expect(layer()).toMatchObject({ what: "Character", x: 860, scale: 150, opacity: 100, parts: [{ name: "Up" }], tied: syllable() });
    // The blink of a part isn't taken for the size of the whole.
    expect(layer().keys).toBeUndefined();
    expect(animation()).toEqual(does());

    await edit({ do: "scale", to: 200 });
    await edit({ do: "place", x: 300 });
    await edit({ do: "opacity", to: 60 });
    expect(layer()).toMatchObject({ x: 300, scale: expect.closeTo(200, 3) as number, opacity: 60, tied: syllable() });
    expect(animation()).toEqual(does());
    await edit({ do: "shift", by: fps });
    expect(layer()).toMatchObject({ start: fps, end: 7 * fps, tied: syllable(1) });
    expect(animation()).toEqual(does(1));
    await edit({ do: "trim", edge: "end", by: -fps });
    expect(layer()).toMatchObject({ end: 6 * fps, tied: syllable(1) });
    expect(animation()).toEqual(does(1));
  });
});
