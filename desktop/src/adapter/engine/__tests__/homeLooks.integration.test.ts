import { HomeLooks, type Look } from "../../homeLooks";
import { isBlack, isPlain } from "../../keptPictures";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Home's look at projects nobody opened, on the real engine. Runs with TOMADA_MCP set and ffmpeg on PATH. */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("a look at a project for Home (TOMADA_MCP)", { timeout: 90_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("names and draws a film, tells an empty and a torn one, draws no effect nobody allowed, and changes no file", async () => {
    type Stat = { mtimeMs: number; size: number };
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string>; writeFile(p: string, d: string): Promise<void>; stat(p: string): Promise<Stat>; utimes(p: string, a: number, m: number): Promise<void>; readdir(p: string): Promise<string[]> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string; stdout: Uint8Array } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-home-`));
    await fs.mkdir(`${root}/media`);
    // Black for a second and a half, then a test card.
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=6", "-vf", "fade=in:st=1.5:d=0.1", "-pix_fmt", "yuv420p", `${root}/media/card.mp4`], { encoding: "utf8" });
    if (made.status !== 0) throw new Error(`ffmpeg failed: ${made.stderr}`);
    const spawn = async (person = "", more: string[] = []) => {
      const t = await spawnEngine(BIN!, root, person, more);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true });
    await client.connect();
    const film = await client.createProject({ name: "cut 7", folder: client.defaultFolder });
    const { imported } = await client.importPaths(film.id, [`${root}/media/card.mp4`]);
    await client.createProject({ name: "nothing", folder: client.defaultFolder });
    await client.createProject({ name: "effect", folder: client.defaultFolder });
    const { imported: again } = await client.importPaths("effect.toma", [`${root}/media/card.mp4`]);
    const agent = new McpClient(await spawn());
    await agent.initialize();
    const clip = (media: string) => ({ op: "add_clip", id: "card", media, stream: "video", track: 0, start: "0", source_in: "0", duration: "6" });
    const edit = async (project: string, ops: object[]) => {
      const { head_revision } = await agent.callTool<{ head_revision: number }>("project_status", { project, detail: "full" });
      await agent.callTool("edit_apply", { project, expected_revision: head_revision, batch_id: `${project}-${head_revision}`, label: "made", ops });
    };
    await edit("cut 7.toma", [{ op: "set_project_name", name: "Low tide" }, clip(imported[0]!.id)]);
    const about = { name: "wash", version: "1.0.0", description: "Mixes the picture.", use_when: "Never.", fails_when: "Always.", kind: "filter", inputs: ["picture"], params: [] };
    await agent.callTool("effect_create", { project: "effect.toma", source: `/* tomada effect\n${JSON.stringify(about)}\n*/\nfn effect(uv: vec2f) -> vec4f { return sample(uv).bgra; }\n` });
    await edit("effect.toma", [clip(again[0]!.id), { op: "add_effect", clip: "card", effect: "wash", id: "w" }]);
    await fs.writeFile(`${root}/torn.toma`, "not a project");
    // Brought from another computer: an engine that may write notes the new time in each project that uses it.
    await fs.utimes(`${root}/media/card.mp4`, 1.7e9, 1.7e9);
    const files = ["cut 7.toma", "nothing.toma", "effect.toma", "torn.toma"];
    const now = () => Promise.all(files.map(async (f) => { const { mtimeMs, size } = await fs.stat(`${root}/${f}`); return [f, mtimeMs, size]; }));
    const [before, there] = [await now(), (await fs.readdir(root)).filter((f) => !f.startsWith("."))];

    // Another person's computer: a home of its own, where no effect was allowed.
    // As the page makes it small (keptPictures.ts), but for the canvas, which there is none of here.
    const small = async (b: Blob) => {
      const { stdout } = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-i", "-", "-f", "rawvideo", "-pix_fmt", "rgba", "-"], { input: new Uint8Array(await b.arrayBuffer()), maxBuffer: 1 << 26 });
      expect(stdout.length).toBe(960 * 540 * 4);
      return isBlack(stdout) || isPlain(stdout) ? null : b;
    };
    const looks = new HomeLooks(() => spawn("-elsewhere", ["--read-only", "--no-cache"]), small);
    const look = (project: string) => looks.look(root, project, undefined, new AbortController().signal);
    const [a, b, c, d] = await Promise.all(files.map(look));
    expect(a).toMatchObject({ name: "Low tide", fps: 30, duration: 180, empty: false, frame: 48 });
    expect((a as Look).picture!.type).toBe("image/png");
    expect(b).toMatchObject({ empty: true, picture: null });
    expect(c).toMatchObject({ empty: false, picture: null });
    expect(d).toBe("unreadable");
    expect(await now()).toEqual(before);
    expect((await fs.readdir(root)).filter((f) => !f.startsWith("."))).toEqual(there);
    looks.stop();
    expect(await procs.at(-1)!.exited).not.toBeUndefined();
  });
});
