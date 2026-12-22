import { EngineClient } from "../engineClient";
import { plainError } from "../errors";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * 22H track reorder against the real engine (contract 0.25 move_track): a sound track moves to the top with its
 * clips and role, what this client holds (a colour) goes with it, a lock stays with its track, and undo and redo put them back.
 * Runs with TOMADA_MCP set and ffmpeg on PATH.
 */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("track reorder against the engine (TOMADA_MCP)", { timeout: 120_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("moves a track with its clips, role and held settings, and undo and redo follow", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-tracks-`));
    await fs.mkdir(`${root}/media`);
    // Different tones: identical files would import as one asset.
    for (const [name, hz] of [["voice", 440], ["music", 220], ["sfx", 880]] as const) {
      const r = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${hz}:sample_rate=48000:duration=2`, `${root}/media/${name}.wav`], { encoding: "utf8" });
      if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
    }
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const created = await client.createProject({ name: "Tracks", folder: client.defaultFolder });
    const { imported } = await client.importPaths(created.id, ["voice", "music", "sfx"].map((n) => `${root}/media/${n}.wav`));
    const hash = (name: string) => imported.find((m) => m.name === `${name}.wav`)!.id;

    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: created.id });
    await mcp.callTool("edit_apply", {
      project: created.id,
      expected_revision: head_revision,
      batch_id: "tracks",
      ops: [
        { op: "set_track", track: 0, role: "dialogue" },
        { op: "set_track", track: 1, role: "music" },
        { op: "set_track", track: 2, role: "effects" },
        { op: "add_clip", id: "voice", media: hash("voice"), stream: "audio", track: 0, start: "0", source_in: "0", duration: "1" },
        { op: "add_clip", id: "bed", media: hash("music"), stream: "audio", track: 1, start: "0", source_in: "0", duration: "1" },
        { op: "add_clip", id: "whoosh", media: hash("sfx"), stream: "audio", track: 2, start: "1/2", source_in: "0", duration: "1" },
      ],
    });
    await client.openProject(created.id);
    await client.applyEdit(created.id, { type: "track", trackId: "A1", patch: { locked: true } });
    await client.applyEdit(created.id, { type: "track", trackId: "A3", patch: { color: "rose" } });

    const view = (seq: { tracks: { id: string; role: string; locked: boolean; color: string | null }[]; clips: { id: string; trackId: string; start: number }[] }) => ({
      tracks: seq.tracks.filter((t) => t.id.startsWith("A")).map((t) => `${t.id} ${t.role}${t.locked ? " locked" : ""}${t.color ? ` ${t.color}` : ""}`),
      whoosh: seq.clips.find((c) => c.id === "whoosh")!.trackId,
    });
    const moved = await client.applyEdit(created.id, { type: "moveTrack", trackId: "A3", to: "A1" }, "Moved Effects track to position 1 of 3");
    expect(view(moved.sequence)).toEqual({ tracks: ["A1 effects rose", "A2 dialogue locked", "A3 music"], whoosh: "A1" });
    expect(moved.sequence.clips.find((c) => c.id === "whoosh")!.start).toBe(15); // timing kept: 1/2 s at 30 fps

    const undone = await client.undo(created.id);
    expect(view(undone!.sequence)).toEqual({ tracks: ["A1 dialogue locked", "A2 music", "A3 effects rose"], whoosh: "A3" });
    const redone = await client.redo(created.id);
    expect(view(redone!.sequence)).toEqual({ tracks: ["A1 effects rose", "A2 dialogue locked", "A3 music"], whoosh: "A1" });

    // The locked one itself stays, and it is said which that is.
    const refused = await client.applyEdit(created.id, { type: "moveTrack", trackId: "A2", to: "A1" }).catch((e: unknown) => e);
    expect(plainError(refused).text).toBe("A2 is locked. Unlock it first.");
    await expect(client.applyEdit(created.id, { type: "moveTrack", trackId: "A1", to: "V1" })).rejects.toMatchObject({ message: "A track moves only among tracks of its kind." });
  });
});
