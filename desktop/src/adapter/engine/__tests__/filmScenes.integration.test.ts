import { afterAll, describe, expect, it } from "vitest";
import { filmHere, filmVoice, sceneLock, scenesIn, unheard } from "../../../domain/scenes";
import type { EditOp } from "../../../domain/edits";
import { heardByEngine } from "../../../domain/mix";
import { sceneId, sceneOf } from "../../../domain/versions";
import type { Project } from "../../../domain/types";
import { EngineClient } from "../engineClient";
import { compareVersions, EXPECTED_ENGINE_CONTRACT } from "../../host/engineVersion";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Scenes of a film as the engine keeps them (docs/film-scenes.md): read, opened, edited, undone and made room for. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}
type Spawn = (c: string, a: string[], o: object) => { status: number | null; stderr: string };

describe.skipIf(!BIN || compareVersions(EXPECTED_ENGINE_CONTRACT, "0.999.0") < 0)("scenes of a film in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  /** Three seconds of the scene "one", then two of a film's own picture, with a voice and a caption from 4 s on. */
  async function setup() {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync: Spawn }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-scenes-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=320x180:d=8:r=30", "-f", "lavfi", "-i", "sine=d=8", "-shortest", "-pix_fmt", "yuv420p", `${root}/a.mp4`], { encoding: "utf8" });
    expect(made.status).toBe(0);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1, exportEngine: spawn });
    await client.connect();
    const { id } = await client.createProject({ name: "Scenes", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn(), { clientName: "claude-code" });
    await mcp.initialize();
    const [media, font] = [(await mcp.callTool<{ hash: string }>("media_import", { project: id, path: "a.mp4" })).hash, (await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" })).hash];
    let batch = 0;
    const agent = async (sequence: string | null, ...ops: object[]) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      return mcp.callTool<{ revision: number }>("edit_apply", { project: id, ...(sequence === null ? {} : { sequence }), expected_revision: head_revision, batch_id: `s${++batch}`, label: "By the agent", ops });
    };
    const text = (name: string, start: string, duration: string) => ({ op: "add_text", id: name, text: name, font, size_px: 60, color: "#ffffff", x: 200, y: 200, start, duration });
    await agent(null, { op: "set_sequence", id: "one", name: "The first" });
    await agent("one", text("hello", "0", "2"), { op: "add_clip", id: "in", media, stream: "video", track: 0, start: "0", source_in: "0", duration: "3" }, { op: "add_clip", id: "in-sound", media, stream: "audio", track: 0, start: "0", source_in: "0", duration: "3" });
    await agent(
      null,
      { op: "add_clip", id: "shown", media: "sequence:one", stream: "video", track: 0, start: "0", source_in: "0", duration: "3", sound: true },
      { op: "add_clip", id: "after", media, stream: "video", track: 0, start: "3", source_in: "0", duration: "2" },
      { op: "add_clip", id: "voice", media, stream: "audio", track: 1, start: "2", source_in: "0", duration: "3" },
    );
    // As the app does: what is opened is shown.
    const open = async (of: string = id): Promise<Project> => {
      const p = await client.openProject(of, { quick: true });
      client.showing(of);
      return p;
    };
    const edit = (of: string, op: EditOp, label = "By hand") => client.applyEdit(of, op, label);
    return { client, id, mcp, root, media, font, agent, text, open, edit, one: sceneId(id, "one") };
  }
  const start = (p: Pick<Project, "sequence">, clip: string) => p.sequence.clips.find((c) => c.id === clip)?.start;

  it("reads each with what is in it, and opens one with the film around it", async () => {
    const { client, id, open, one, media } = await setup();
    const film = await open();
    expect(client.unsupported("addScene")).toBeNull();
    const [s] = scenesIn(film.sequence);
    expect(s).toMatchObject({ n: 1, scene: { id: "one", name: "The first", runs: 90, layers: 1, clips: 1, sounds: 1 }, clip: { id: "shown", scene: { id: "one", asset: { name: "The first", duration: 90 } } } });
    expect(unheard(film.sequence, s!)).toBe(false);
    expect(film.media.map((m) => m.id)).toEqual([media]);
    // Its sound is heard while the film plays: only the engine has it, whatever else is in the film.
    const sound = film.sequence.clips.find((c) => c.scene && c.trackId.startsWith("A"))!;
    expect([heardByEngine(film.sequence), heardByEngine(film.sequence, sound.start), heardByEngine({ ...film.sequence, clips: film.sequence.clips.filter((c) => c !== sound) })]).toEqual([true, true, false]);
    const inside = await open(one);
    expect([inside.id, sceneOf(inside.id), inside.name]).toEqual([one, "one", film.name]);
    expect(inside.sequence.layers!.map((l) => [l.id, l.start, l.end])).toEqual([["hello", 0, 60]]);
    expect(inside.sequence.clips.map((c) => c.id).sort()).toEqual(["in", "in-sound"]);
    expect([inside.sequence.fps, inside.sequence.scenes, scenesIn(inside.film).length]).toEqual([film.sequence.fps, undefined, 1]);
    // What is asked of the preview names it.
    expect(client.livePicture(one)).toMatchObject({ sequence: "one" });
    expect(client.livePicture(id)).not.toHaveProperty("sequence");
  });

  /** How loud a tone of `hz` is in half a second of what the film plays from `at` on. */
  const tone = (hz: number, { left, first, rate }: { left: Float32Array; first: number; rate: number }) => {
    let [re, im] = [0, 0];
    left.forEach((v, i) => ((re += v * Math.cos((2 * Math.PI * hz * (first + i)) / rate)), (im += v * Math.sin((2 * Math.PI * hz * (first + i)) / rate))));
    return (2 * Math.hypot(re, im)) / left.length;
  };

  it("plays the sound of a scene in a film of nothing but plain files, alone and beside one of the film's own", async () => {
    const { client, id, mcp, root, agent, open } = await setup();
    const cp = await nodeModule<{ spawnSync: Spawn }>("node:child_process");
    expect(cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=f=1000:d=5", "-c:a", "pcm_s16le", `${root}/own.wav`], { encoding: "utf8" }).status).toBe(0);
    const { hash } = await mcp.callTool<{ hash: string }>("media_import", { project: id, path: "own.wav" });
    // The scene's tone is of 440 from 0 to 3 s, the film's own of 1000 from 1 s on. The voice, of 440 too, goes.
    await agent(null, { op: "remove_clip", id: "voice" }, { op: "add_clip", id: "own", media: hash, stream: "audio", track: 1, start: "1", source_in: "0", duration: "4" });
    const { sequence: seq } = await open();
    expect(seq.clips.filter((c) => c.made || c.speed || c.effects?.length)).toEqual([]);
    expect(heardByEngine(seq)).toBe(true);
    // Players of files would be given the film's own alone.
    const { engine, pin } = client.previewAudio(id)!;
    const at = async (seconds: number) => {
      const w = await engine.window(pin, seconds * pin.rate, pin.rate / 2);
      return [440, 1000].map((hz) => tone(hz, { left: w.left, first: w.first, rate: pin.rate }) > 0.02);
    };
    expect([await at(0.25), await at(1.5), await at(3.5)]).toEqual([[true, false], [true, true], [false, true]]);
  });

  it("plays the film where it shows the scene, on the scene's clock, and nothing where it doesn't", async () => {
    const { client, id, agent, open } = await setup();
    // The film shows the scene from its second 1 to 2.5 and at its own 6 s; the voice is there from 6.5 s on. The scene is silent itself.
    await agent("one", { op: "remove_clip", id: "in-sound" });
    await agent(null, { op: "remove_clip", id: "shown" }, { op: "remove_clip", id: "voice" }, { op: "add_clip", id: "again", media: "sequence:one", stream: "video", track: 0, start: "6", source_in: "1", duration: "3/2" }, { op: "add_clip", id: "says", media: (await open()).media[0]!.id, stream: "audio", track: 1, start: "13/2", source_in: "0", duration: "3" });
    await open();
    const inside = await open(sceneId(id, "one"));
    const place = filmHere(inside, "again")!;
    expect(place).toEqual({ from: 30, to: 75, by: 150 });
    expect(filmVoice(inside.film!, place).map((c) => [c.id, c.start, c.duration, c.sourceIn])).toEqual([["says", 45, 30, 0]]);
    const { engine, pin } = client.previewFilm(inside.id, place)!;
    expect([pin.sequence, pin.total]).toEqual(["one", 3 * 48000]);
    const loud = async (from: number, to: number) => {
      const w = await engine.window(pin, from * pin.rate, (to - from) * pin.rate);
      expect([w.first, w.end, w.left.length]).toEqual([from * pin.rate, to * pin.rate, (to - from) * pin.rate]);
      return Math.max(...w.left) > 0.01;
    };
    expect([await loud(0, 0.5), await loud(1, 1.5), await loud(1.5, 2), await loud(2.5, 3)]).toEqual([false, false, true, false]);
    // Across the end of what the film shows: sound up to there, silence after.
    const { left } = await engine.window(pin, 2.25 * pin.rate, 0.5 * pin.rate);
    expect([Math.max(...left.subarray(0, 11_900)) > 0.01, Math.max(...left.subarray(12_000))]).toEqual([true, 0]);
    expect(await engine.prewarm(pin, 0, pin.rate / 2)).toBeNull();
    // Muted in the film, it isn't heard here either.
    expect(client.previewFilm(inside.id, place, [])!.pin.sound!()).not.toBe(pin.sound!());
  });

  it("keeps an edit in the scene it was made in, with an Undo of its own, and the film knows of it", async () => {
    const { client, id, open, one, edit, agent } = await setup();
    await open();
    await open(one);
    const r = await edit(one, { type: "removeLayers", ids: ["hello"] }, "Remove hello");
    expect([r.sequence.layers, r.canUndo, r.undoLabel]).toEqual([undefined, true, "Remove hello"]);
    expect(scenesIn((await open()).sequence)[0]!.scene).toMatchObject({ layers: 0, runs: 90 });
    // Something else in the film since: it is no matter to the scene.
    await edit(id, { type: "track", trackId: "A2", patch: { muted: true } }, "Mute A2");
    await open(one);
    expect(await client.historyState(one)).toMatchObject({ canUndo: true, undoLabel: "Remove hello" });
    const back = await client.undo(one);
    expect([back!.sequence.layers!.length, back!.canUndo, back!.canRedo]).toEqual([1, false, true]);
    expect((await open()).sequence.tracks.find((t) => t.id === "A2")!.muted).toBe(true);
    await open(one);
    expect((await client.redo(one))!.sequence.layers).toBeUndefined();
    // An agent in the same scene meanwhile: nothing is put on top of that unseen.
    await agent("one", { op: "remove_clip", id: "in" });
    await expect(edit(one, { type: "delete", clipIds: ["in-sound"] })).rejects.toMatchObject({ code: "stale_revision" });
  });

  it("makes one, fits it with room for what comes after, and takes it away with its clip", async () => {
    const { client, id, open, edit, media } = await setup();
    const film = await open();
    const at = 90;
    let r = await edit(id, { type: "addScene", id: "two", clipId: "c-two", name: "The second", at, duration: 150 }, "New scene");
    expect([start(r, "after"), start(r, "voice"), start(r, "c-two")]).toEqual([90 + 150, start(film, "voice"), 90]);
    const two = sceneId(id, "two");
    expect((await open(two)).sequence.clips).toEqual([]);
    await edit(two, { type: "batch", ops: [{ type: "insert", id: "v", clip: { trackId: "V1", assetId: media, start: 0, sourceIn: 0, duration: 60, linkId: "l" } }, { type: "insert", id: "a", clip: { trackId: "A1", assetId: media, start: 0, sourceIn: 0, duration: 60, linkId: "l" } }] });
    const back = await open();
    const [, s] = scenesIn(back.sequence);
    expect([s!.scene.runs, unheard(back.sequence, s!)]).toEqual([60, true]);
    r = await edit(id, { type: "batch", ops: [{ type: "sceneSound", clipId: "c-two", track: 0 }, { type: "fitScene", clipId: "c-two" }] }, "Fit scene 2");
    const [picture, sound] = ["c-two", "c-two-sound"].map((c) => r.sequence.clips.find((x) => x.id === c)!);
    expect([picture!.duration, sound!.duration, sound!.start, sound!.linkId === picture!.linkId, start(r, "after")]).toEqual([60, 60, 90, true, 150]);
    // One step: all of it goes back.
    const undone = await client.undo(id);
    expect([undone!.sequence.clips.find((c) => c.id === "c-two")!.duration, start(undone!, "after")]).toEqual([150, 240]);
    await client.redo(id);
    r = await edit(id, { type: "nameScene", id: "two", name: "Another name" }, "Rename scene");
    expect(scenesIn(r.sequence)[1]!.scene.name).toBe("Another name");
    r = await edit(id, { type: "delete", clipIds: ["c-two", "c-two-sound"] }, "Delete scene 2");
    expect(r.sequence.scenes!.map((x) => x.id)).toEqual(["one"]);
    expect(scenesIn((await client.undo(id))!.sequence)).toHaveLength(2);
  });

  it("hears of an agent in another scene, and in which", async () => {
    const { client, id, open, one, agent, text } = await setup();
    await agent(null, { op: "set_sequence", id: "two" });
    await agent("two", text("other", "0", "1"));
    await open(one);
    let news = 0;
    const stop = client.watchChanges(one, () => news++, () => {});
    await expect.poll(() => client.changedElsewhere(one)).toBe(false);
    await agent("two", text("more", "1", "1"));
    await expect.poll(() => news).toBeGreaterThan(0);
    expect(await client.changedElsewhere(one)).toBe(true);
    const now = await open(one);
    expect(now.sequence.layers!.map((l) => l.id)).toEqual(["hello"]);
    expect(now.film!.scenes!.find((s) => s.id === "two")!.layers).toBe(2);
    expect(client.broughtBy(one)).toMatchObject([{ author: "claude-code", scene: "two" }]);
    // Gone while it is open: that is said, and the film is still there.
    await agent(null, { op: "remove_clip", id: "shown" }, { op: "remove_sequence", id: "one" });
    await expect.poll(() => client.changedElsewhere(one)).toBe(true);
    await expect(open(one)).rejects.toMatchObject({ code: "not_found" });
    stop();
    expect((await open(id)).sequence.scenes!.map((s) => s.id)).toEqual(["two"]);
  });

  it("plays a scene's own sound inside it, and the film's in the film", async () => {
    const { client, id, open, one, edit } = await setup();
    await open();
    // The film's own voice goes on under the scene: from inside, it isn't heard.
    const film = client.previewAudio(id)!;
    await open(one);
    const inside = client.previewAudio(one)!;
    expect([film.pin.total, inside.pin.total, inside.pin.sequence, film.pin.sequence]).toEqual([5 * 48000, 3 * 48000, "one", undefined]);
    const heard = async (of: string, at: number) => {
      const { engine, pin } = client.previewAudio(of)!;
      const { left } = await engine.window(pin, at * 48000, 4800);
      return Math.max(...left);
    };
    expect(await heard(one, 1)).toBeGreaterThan(0.01);
    await edit(one, { type: "delete", clipIds: ["in-sound"] }, "Delete the sound");
    // Now it is silent inside, where the film plays its voice; and the film heard of the change.
    expect(await heard(one, 2.5).catch(() => 0)).toBe(0);
    await open();
    expect(await heard(id, 2.5)).toBeGreaterThan(0.01);
    expect(client.previewAudio(id)!.pin.sound!()).not.toBe(film.pin.sound!());
  });

  it("brings several projects in as one step, and says of one that doesn't fit why, before", async () => {
    const { client, id, open, mcp, media, root, text } = await setup();
    const part = async (name: string, settings: object, seconds: string, ...more: object[]) => {
      const project = `${name}.toma`;
      await mcp.callTool("project_create", { project, width: 1920, height: 1080, frame_rate: "30", ...settings });
      const { hash } = await mcp.callTool<{ hash: string }>("media_import", { project, path: "a.mp4" });
      expect(hash).toBe(media);
      const font = (await mcp.callTool<{ hash: string }>("asset_import", { project, path: "font.otf", kind: "font" })).hash;
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project });
      await mcp.callTool("edit_apply", { project, expected_revision: head_revision, batch_id: "fill", ops: [{ ...text("title", "0", "1"), font }, { op: "add_clip", id: "v", media: hash, stream: "video", track: 0, start: "0", source_in: "0", duration: seconds }, { op: "add_clip", id: "v-sound", media: hash, stream: "audio", track: 0, start: "0", source_in: "0", duration: seconds }, ...more] });
      return `${root}/${project}`;
    };
    const film = await open();
    const { width, height } = film.sequence.frame;
    const files = [await part("part 1", { width, height }, "2", { op: "set_master_gain", gain_db: -6 }), await part("part 2", { width, height }, "4")];
    const fits = await Promise.all(files.map((f) => client.projectFits(id, f)));
    expect(fits).toEqual([{ seconds: 2, layers: 1, clips: 1, sounds: 1, gainDb: -6, why: null }, { seconds: 4, layers: 1, clips: 1, sounds: 1, why: null }]);
    expect((await client.projectFits(id, await part("slow", { width, height, frame_rate: "25" }, "2"))).why).toBe("It has 25 frames a second, this film 30.");
    expect((await client.projectFits(id, await part("small", { width: 640, height: 360 }, "2"))).why).toBe(`It is 640 × 360, this film ${width} × ${height}.`);
    await expect(client.projectFits(id, "/tmp/elsewhere.toma")).rejects.toThrow(/^It lies outside the folder this film works in/);

    const at = 90;
    const r = await client.applyEdit(id, { type: "importScenes", at, scenes: files.map((file, i) => ({ id: `p${i + 1}`, clipId: `c${i + 1}`, name: `Part ${i + 1}`, file, duration: [60, 120][i]!, sound: true, ...(fits[i]!.gainDb ? { gainDb: fits[i]!.gainDb } : {}) })) }, "Bring in 2 projects");
    expect(scenesIn(r.sequence).map(({ n, scene, clip }) => [n, scene.name, scene.runs, scene.layers, clip.start, clip.duration])).toEqual([[1, "The first", 90, 1, 0, 90], [2, "Part 1", 60, 1, 90, 60], [3, "Part 2", 120, 1, 150, 120]]);
    expect([start(r, "after"), start(r, "voice")]).toEqual([270, 60]);
    // Each has its sound beside it, at the level its project had.
    expect(["c1-sound", "c2-sound"].map((c) => r.sequence.clips.find((x) => x.id === c)!.levels!.gainDb)).toEqual([-6, 0]);
    expect(scenesIn(r.sequence).map((s) => unheard(r.sequence, s))).toEqual([false, false, false]);
    expect((await open(sceneId(id, "p2"))).sequence.clips.map((c) => c.duration)).toEqual([120, 120]);
    await open();
    const back = await client.undo(id);
    expect([scenesIn(back!.sequence).length, start(back!, "after")]).toEqual([1, 90]);
  });

  it("asks only for the scenes that are others now, and has all of them", async () => {
    const { client, id, mcp, open, one, edit, agent, text } = await setup();
    await agent(null, { op: "set_sequence", id: "two", name: "The second" });
    await agent("two", text("other", "0", "2"));
    await open();
    const { mcp: line } = client as unknown as { mcp: McpClient };
    const asked: unknown[] = [];
    const call = line.callTool.bind(line);
    line.callTool = ((name: string, args: { scenes?: string[] }, ...more: []) => (name === "project_status" && asked.push(args.scenes), call(name, args, ...more))) as typeof line.callTool;
    await open(one);
    asked.length = 0;
    const r = await edit(one, { type: "removeLayers", ids: ["hello"] });
    expect([asked, r.sequence.layers]).toEqual([[["one"]], undefined]);
    // The other one was changed by an agent: found by its hash, and asked for by itself.
    await agent("two", text("more", "0", "1"));
    asked.length = 0;
    const film = await open();
    expect(asked).toEqual([[], ["two"]]);
    expect(film.sequence.scenes!.map((s) => [s.id, s.layers])).toEqual([["one", 0], ["two", 2]]);
    // As it would be asked for whole.
    const { state } = await mcp.callTool<{ state: { sequences: object[] } }>("project_status", { project: id, detail: "full" });
    expect((client as unknown as { whole: Map<string, { state: { sequences: object[] } }> }).whole.get(id)!.state.sequences).toEqual(state.sequences);
  });

  it("refuses an edit in a scene that is locked in the film", async () => {
    const { client, id, open, one, edit } = await setup();
    await open();
    await edit(id, { type: "track", trackId: "V1", patch: { locked: true } }, "Lock V1");
    await edit(id, { type: "track", trackId: "A1", patch: { locked: true } }, "Lock A1");
    expect(sceneLock((await open(one)).film!, "one")).toBe("Scene 1 can’t change: V1 is locked in the film. Unlock it there first.");
    await expect(edit(one, { type: "removeLayers", ids: ["hello"] })).rejects.toMatchObject({ code: "invalid_op" });
    expect(await client.undo(one)).toBeNull();
  });

  it("goes in and back without asking the engine, while nothing changed", async () => {
    const { client, id, open, one } = await setup();
    await open();
    const stop = client.watchChanges(id, () => {}, () => {});
    await expect.poll(async () => (await client.changedElsewhere(id)) === false).toBe(true);
    const asked: string[] = [];
    const mcp = (client as unknown as { mcp: McpClient }).mcp;
    const call = mcp.callTool.bind(mcp);
    mcp.callTool = ((name: string, ...rest: unknown[]) => (asked.push(name), (call as (...a: unknown[]) => unknown)(name, ...rest))) as typeof mcp.callTool;
    expect((await open(one)).sequence.layers).toHaveLength(1);
    expect(asked).toEqual([]);
    stop();
  });
});
