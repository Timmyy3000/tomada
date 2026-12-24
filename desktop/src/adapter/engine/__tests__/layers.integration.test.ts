import { placedAt, valueAt } from "../../../domain/properties";
import type { Project } from "../../../domain/types";
import { picturesAt } from "../../../features/viewer/playback";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Preview draws what export draws: the layers the viewer stacks (picturesAt) and
 * where it places each one (placedAt) against the engine's render_png of the
 * same frame. An inset framed fit is found in the render and its box compared;
 * a translucent layer's mix and a fill layer that hides the track below are
 * read from pixels. Runs with TOMADA_MCP set and ffmpeg on PATH.
 */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  readFile(p: string): Promise<Uint8Array>;
  realpath(p: string): Promise<string>;
  access(p: string): Promise<void>;
}
type Spawn = (c: string, a: string[], o: object) => { status: number | null; stderr: string };

describe.skipIf(!BIN)("preview layers against the engine's render_png (TOMADA_MCP)", { timeout: 180_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("stacks and places every layer where the export draws it", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync: Spawn }>("node:child_process");
    const ffmpeg = (args: string[]) => {
      const r = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", ...args], { encoding: "utf8" });
      if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
    };
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-layers-`));
    await fs.mkdir(`${root}/media`);
    await fs.mkdir(`${root}/frames`);
    // Solid colours: a full-frame blue and green, and a 4:3 red that fit and fill frame differently.
    for (const [name, colour, size] of [
      ["blue", "blue", "1920x1080"],
      ["green", "lime", "1920x1080"],
      ["red", "red", "640x480"],
    ] as const)
      ffmpeg(["-f", "lavfi", "-i", `color=c=${colour}:s=${size}:d=8:r=30`, "-c:v", "libx264", "-pix_fmt", "yuv420p", `${root}/media/${name}.mp4`]);

    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const exists = (p: string) => fs.access(p).then(() => true, () => false);
    const client = new EngineClient(t, root, { mediaPresent: exists, now: () => 1 });
    await client.connect();
    const created = await client.createProject({ name: "Layers", folder: client.defaultFolder });
    const { imported } = await client.importPaths(created.id, ["blue", "green", "red"].map((n) => `${root}/media/${n}.mp4`));
    const hash = (name: string) => imported.find((m) => m.name === `${name}.mp4`)!.id;

    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: created.id });
    await mcp.callTool("edit_apply", {
      project: created.id,
      expected_revision: head_revision,
      batch_id: "layers-check",
      ops: [
        { op: "add_clip", id: "base", media: hash("blue"), stream: "video", track: 0, start: "0", source_in: "0", duration: "6" },
        { op: "add_clip", id: "only-green", media: hash("green"), stream: "video", track: 0, start: "6", source_in: "0", duration: "1" },
        // 0–2 s: an inset, fit then scaled and moved. 2–4 s: a translucent overlay. 4–6 s: fill hides the base.
        { op: "add_clip", id: "inset", media: hash("red"), stream: "video", track: 1, start: "0", source_in: "0", duration: "2" },
        { op: "set_transform", clip: "inset", x: 480, y: -240, scale: 0.25, framing: "fit" },
        { op: "add_clip", id: "veil", media: hash("green"), stream: "video", track: 1, start: "2", source_in: "0", duration: "2" },
        { op: "set_transform", clip: "veil", opacity: 0.5 },
        // From 7 s on, off the frames: there for 76/75 s, then gone at once.
        { op: "add_clip", id: "late", media: hash("green"), stream: "video", track: 0, start: "526/75", source_in: "0", duration: "3/2" },
        { op: "set_keyframes", clip: "late", property: "opacity", keys: [{ at: "0", value: 1 }, { at: "76/75", value: 0, ease: "hold" }] },
        { op: "add_clip", id: "cover", media: hash("red"), stream: "video", track: 1, start: "4", source_in: "0", duration: "2", framing: "fill" },
      ],
    });

    const project: Project = await client.openProject(created.id);
    const seq = project.sequence;
    const { width: W, height: H } = seq.frame;
    /** The engine's picture at a frame, as RGB bytes. */
    const render = async (frame: number) => {
      await mcp.callTool("render_png", { project: created.id, frame, output: `frames/${frame}.png`, overwrite: true });
      ffmpeg(["-i", `${root}/frames/${frame}.png`, "-f", "rawvideo", "-pix_fmt", "rgb24", `${root}/frames/${frame}.rgb`]);
      const px = await fs.readFile(`${root}/frames/${frame}.rgb`);
      expect(px.length).toBe(W * H * 3);
      return (x: number, y: number) => [px[(y * W + x) * 3]!, px[(y * W + x) * 3 + 1]!, px[(y * W + x) * 3 + 2]!] as const;
    };
    const near = (a: readonly number[], b: readonly number[], tol: number) => a.every((v, i) => Math.abs(v - b[i]!) <= tol);
    const ids = (frame: number) => picturesAt(seq, project.media, frame).map((l) => l.clip.id);

    // A held key of a clip between two frames: the app has it jump at the very frame the engine draws it gone.
    const late = seq.clips.find((c) => c.id === "late")!;
    const jump = late.start + late.keyframes![0]!.keys[1]!.at;
    const there = async (frame: number) => (await render(frame))(W >> 1, H >> 1)[1] > 60;
    expect([valueAt(late, { property: "opacity" }, jump - 1), valueAt(late, { property: "opacity" }, jump)]).toEqual([100, 0]);
    expect([await there(late.start - 1), await there(late.start), await there(jump - 1), await there(jump)]).toEqual([false, true, true, false]);

    // The inset: two layers, and the red box the engine drew is the box the viewer places.
    const f1 = Math.round(seq.fps);
    expect(ids(f1)).toEqual(["base", "inset"]);
    const p = placedAt(seq.frame, seq.clips.find((c) => c.id === "inset")!, project.media.find((m) => m.id === hash("red")), f1);
    const at1 = await render(f1);
    const red = at1(Math.round(p.left + p.width / 2), Math.round(p.top + p.height / 2));
    const blue = at1(0, 0);
    const isRed = (x: number, y: number) => near(at1(x, y), red, 40);
    let [x0, y0, x1, y1] = [W, H, -1, -1];
    for (let y = 0; y < H; y += 1)
      for (let x = 0; x < W; x += 1)
        if (isRed(x, y)) [x0, y0, x1, y1] = [Math.min(x0, x), Math.min(y0, y), Math.max(x1, x), Math.max(y1, y)];
    const want = {
      left: p.left + (p.width * (1 - p.scale)) / 2,
      top: p.top + (p.height * (1 - p.scale)) / 2,
      width: p.width * p.scale,
      height: p.height * p.scale,
    };
    expect(Math.abs(x0 - want.left)).toBeLessThanOrEqual(2);
    expect(Math.abs(y0 - want.top)).toBeLessThanOrEqual(2);
    expect(Math.abs(x1 + 1 - (want.left + want.width))).toBeLessThanOrEqual(2);
    expect(Math.abs(y1 + 1 - (want.top + want.height))).toBeLessThanOrEqual(2);

    // The veil: both layers, mixed by the opacity the viewer gives the top one.
    const f3 = Math.round(3 * seq.fps);
    expect(ids(f3)).toEqual(["base", "veil"]);
    const veil = placedAt(seq.frame, seq.clips.find((c) => c.id === "veil")!, project.media.find((m) => m.id === hash("green")), f3);
    expect(veil.opacity).toBe(0.5);
    const green = (await render(Math.round(6.5 * seq.fps)))(W / 2, H / 2);
    const mixed = blue.map((b, i) => veil.opacity * green[i]! + (1 - veil.opacity) * b);
    expect(near((await render(f3))(W / 2, H / 2), mixed, 8)).toBe(true);

    // The cover: fill covers the frame with no transform, so nothing below is stacked or drawn.
    const f5 = Math.round(5 * seq.fps);
    expect(ids(f5)).toEqual(["cover"]);
    expect(near((await render(f5))(0, 0), red, 40)).toBe(true);
    mcp.close();
  });
});
