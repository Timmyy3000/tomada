import { assetOf, clipName } from "../../../domain/clips";
import { heardByEngine } from "../../../domain/mix";
import { enginePeaks } from "../../peakSource";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Sounds the engine makes itself (docs/sounds.md): clips whose media is no file. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
  mkdir(p: string): Promise<void>;
}

describe.skipIf(!BIN)("made sounds in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  async function film(ops: object[]) {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-sounds-`));
    // As the app makes it before an export.
    await fs.mkdir(`${root}/exports`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Sounds", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "sounds", ops });
    mcp.close();
    return { client, id, project: await client.openProject(id) };
  }

  it("shows a film with one: it is no file nobody has heard of", async () => {
    const { client, id } = await film([{ op: "set_sound", id: "hit", sound: "impact", track: 0, start: 1 }]);
    expect(client.livePicture(id)).not.toBeNull();
  });

  it("names it, draws its levels, and changes it like any clip", async () => {
    const { client, id, project } = await film([
      { op: "set_moment", id: "lands", at: "1" },
      { op: "set_sound", id: "hit", sound: "impact", track: 0, start: { moment: "lands" }, params: { weight: 0.8 } },
      { op: "set_sound", id: "heart", sound: "heartbeat", track: 1, start: 0, duration: 40 },
      { op: "add_effect", clip: "heart", effect: "phone", id: "p" },
      { op: "set_keyframes", clip: "heart", property: "effect", effect: "p", param: "amount", keys: [{ at: 0, value: 0 }, { at: 2, value: 1 }] },
    ]);
    let seq = project.sequence;
    const { fps } = seq;
    const clip = (name = "hit") => seq.clips.find((c) => c.id === name)!;
    expect(seq.clips.map((c) => clipName(project.media, c)).sort()).toEqual(["Heartbeat", "Impact"]);
    expect(project.media).toEqual([]);
    expect(clip().made!.params).toContainEqual({ name: "Weight", value: "0.8" });
    expect(clip().tied).toEqual([{ at: 0, moment: "lands" }]);
    expect(heardByEngine(seq)).toBe(true);
    // No key of a sound's effect is taken for one of a picture.
    expect(clip("heart")).toMatchObject({ effects: [{ effect: "phone" }] });
    expect(clip("heart").keyframes).toBeUndefined();
    expect(clip("heart").seeThrough).toBeUndefined();

    const levels = async (name?: string) => (await enginePeaks.get(clip(name).made!.asset.url!)!()).peak;
    const [short, long] = [await levels(), await levels("heart")];
    expect(Math.max(...short)).toBeGreaterThan(5000);
    expect(short.length).toBeLessThan(5000);
    expect(Math.max(...long.subarray(38_000, 40_000))).toBeGreaterThan(1000);
    // All of it is on the timeline already, and the other one goes on for an hour.
    expect(Math.abs(assetOf([], clip())!.duration - clip().duration)).toBeLessThanOrEqual(1);
    expect(assetOf([], clip("heart"))!.duration).toBe(3600 * fps);

    const edit = async (op: Parameters<typeof client.applyEdit>[1]) => void (seq = (await client.applyEdit(id, op)).sequence);
    const was = clip().duration;
    await edit({ type: "trim", clipId: "hit", edge: "end", delta: -15 });
    await edit({ type: "move", clipIds: ["hit"], delta: fps });
    expect(clip()).toMatchObject({ start: 2 * fps, duration: was - 15, made: { asset: { name: "Impact" } } });
    await edit({ type: "split", clipIds: ["hit"], at: 2 * fps + 10 });
    expect(seq.clips.filter((c) => clipName([], c) === "Impact")).toHaveLength(2);
    await edit({ type: "updateEffect", clipId: "heart", id: "p", patch: { bypass: true } });
    expect(clip("heart").effects![0]!.bypass).toBe(true);
    await edit({ type: "delete", clipIds: ["heart"] });
    seq = (await client.undo(id))!.sequence;
    expect(clip("heart").made!.asset.name).toBe("Heartbeat");
    expect(client.livePicture(id)).not.toBeNull();
  });

  it("exports a film with one, and looks for no file of it", async () => {
    const { client, id, project } = await film([{ op: "set_sound", id: "hit", sound: "impact", track: 0, start: 0 }]);
    const r = await client.exportVideo(id);
    expect(r.frames).toBeGreaterThanOrEqual(project.sequence.clips[0]!.duration);
  });
});
