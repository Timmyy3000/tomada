import { EngineClient } from "../engineClient";
import { compareVersions, EXPECTED_ENGINE_CONTRACT } from "../../host/engineVersion";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Hide and lock as the engine stores them (docs/hide-and-lock.md). Runs with TOMADA_MCP set to one of contract 0.44 or later. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}
type Spawn = (c: string, a: string[], o: object) => { status: number | null; stderr: string };

describe.skipIf(!BIN || compareVersions(EXPECTED_ENGINE_CONTRACT, "0.44.0") < 0)("hide and lock in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("keeps a track's and a layer's across a restart, undoes them, and says what is locked", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync: Spawn }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-hide-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=320x180:d=2:r=30", "-f", "lavfi", "-i", "sine=d=2", "-shortest", "-pix_fmt", "yuv420p", `${root}/a.mp4`], { encoding: "utf8" });
    expect(made.status).toBe(0);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Hide", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const [media, font] = [(await mcp.callTool<{ hash: string }>("media_import", { project: id, path: "a.mp4" })).hash, (await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" })).hash];
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: head_revision,
      batch_id: "a",
      ops: [
        { op: "add_clip", id: "p", media, stream: "video", track: 0, start: "0", source_in: "0", duration: "2" },
        { op: "add_clip", id: "s", media, stream: "audio", track: 0, start: "0", source_in: "0", duration: "2" },
        { op: "add_text", id: "line-we-1", text: "We", font, size_px: 60, color: "#ffffff", x: 20, y: 90, start: "0", duration: "2" },
        { op: "add_text", id: "line-are-2", text: "are", font, size_px: 60, color: "#ffffff", x: 160, y: 90, start: "0", duration: "2" },
      ],
    });
    let seq = (await client.openProject(id)).sequence;
    const track = (t: string) => seq.tracks.find((x) => x.id === t)!;
    const words = ["line-we-1", "line-are-2"];
    expect(client.unsupported("layerState")).toBeNull();

    seq = (await client.applyEdit(id, { type: "track", trackId: "V1", patch: { hidden: true } })).sequence;
    seq = (await client.applyEdit(id, { type: "track", trackId: "A1", patch: { locked: true } })).sequence;
    seq = (await client.applyEdit(id, { type: "layerState", ids: ["line-we-1"], patch: { hidden: true } })).sequence;
    // All of the group: the one hidden already is left out, or the engine would refuse them all.
    seq = (await client.applyEdit(id, { type: "layerState", ids: words, patch: { hidden: true } })).sequence;
    seq = (await client.applyEdit(id, { type: "layerState", ids: words, patch: { locked: true } })).sequence;
    expect([track("V1").hidden, track("V1").locked, track("A1").locked]).toEqual([true, false, true]);
    expect(seq.layers!.map((l) => [l.hidden, l.locked])).toEqual([[true, true], [true, true]]);

    // What is locked refuses an edit, in words a person knows.
    const { plainError } = await import("../errors");
    const why = (p: Promise<unknown>) => p.then(() => "taken", (e: unknown) => plainError(e).text);
    expect(await why(client.applyEdit(id, { type: "delete", clipIds: ["s"] }))).toBe("A1 is locked. Unlock it first.");
    expect(await why(client.applyEdit(id, { type: "layers", ids: words, act: { do: "move", dx: 5, dy: 0 } }))).toBe("That text or graphic is locked. Unlock it first.");

    // Another client, as after a restart, has them too.
    const again = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    seq = (await again.openProject(id)).sequence;
    expect([track("V1").hidden, track("A1").locked, seq.layers!.every((l) => l.hidden && l.locked)]).toEqual([true, true, true]);
    // Opened there, it has nothing to take back; where the edits were made, Undo takes back the lock.
    expect(await again.undo(id)).toBeNull();
    seq = (await client.undo(id))!.sequence;
    expect(seq.layers!.map((l) => [!!l.hidden, !!l.locked])).toEqual([[true, false], [true, false]]);
    seq = (await client.applyEdit(id, { type: "track", trackId: "V1", patch: { hidden: false } })).sequence;
    expect(track("V1").hidden).toBe(false);
    mcp.close();
  });
});
