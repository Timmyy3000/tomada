import { levelAt, masterAmp, MIX_RATE } from "../../../domain/mix";
import type { Project } from "../../../domain/types";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Preview matches export: the levels the viewer plays each clip at (domain/mix)
 * against what the engine's render_audio writes, stem by stem, over 50 ms
 * windows: fades, a ramped level change, a clip level and a duck with attack and recovery.
 * Runs with TOMADA_MCP set and ffmpeg on PATH, like engine.integration.test.ts.
 */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  readFile(p: string): Promise<Uint8Array>;
  realpath(p: string): Promise<string>;
  access(p: string): Promise<void>;
}

/** Left channel of a float32 .wav. */
function wavLeft(bytes: Uint8Array): Float32Array {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at: number) => String.fromCharCode(...bytes.subarray(at, at + 4));
  let at = 12;
  let channels = 2;
  while (at + 8 <= bytes.length) {
    const size = view.getUint32(at + 4, true);
    if (tag(at) === "fmt ") channels = view.getUint16(at + 10, true);
    if (tag(at) === "data") {
      const n = Math.floor(size / 4 / channels);
      const out = new Float32Array(n);
      for (let i = 0; i < n; i++) out[i] = view.getFloat32(at + 8 + i * 4 * channels, true);
      return out;
    }
    at += 8 + size + (size % 2);
  }
  throw new Error("no data chunk");
}

const rms = (x: Float32Array, from: number, to: number) => {
  let s = 0;
  for (let i = from; i < to; i++) s += x[i]! * x[i]!;
  return Math.sqrt(s / (to - from));
};
const db = (v: number) => 20 * Math.log10(Math.max(v, 1e-9));

describe.skipIf(!BIN)("preview levels against the engine's render_audio (TOMADA_MCP)", { timeout: 120_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("plays every stem within 0.5 dB of the export", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-mix-`));
    await fs.mkdir(`${root}/media`);
    const tones = { voice: 440, music: 220, sfx: 880 };
    for (const [name, hz] of Object.entries(tones)) {
      const r = cp.spawnSync(
        "ffmpeg",
        ["-loglevel", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${hz}:sample_rate=48000:duration=8`, "-ac", "2", "-c:a", "pcm_f32le", `${root}/media/${name}.wav`],
        { encoding: "utf8" },
      );
      if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
    }

    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const exists = (p: string) => fs.access(p).then(() => true, () => false);
    const client = new EngineClient(t, root, { mediaPresent: exists, now: () => 1 });
    await client.connect();
    const created = await client.createProject({ name: "Mix", folder: client.defaultFolder });
    const { imported } = await client.importPaths(
      created.id,
      Object.keys(tones).map((n) => `${root}/media/${n}.wav`),
    );
    const hash = (name: string) => imported.find((m) => m.name === `${name}.wav`)!.id;

    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: created.id });
    await mcp.callTool("edit_apply", {
      project: created.id,
      expected_revision: head_revision,
      batch_id: "mix-check",
      ops: [
        { op: "set_track", track: 0, role: "dialogue" },
        { op: "set_track", track: 1, role: "music" },
        { op: "set_track", track: 2, role: "effects" },
        { op: "add_clip", id: "voice", media: hash("voice"), stream: "audio", track: 0, start: "2", source_in: "0", duration: "3" },
        { op: "add_clip", id: "bed", media: hash("music"), stream: "audio", track: 1, start: "0", source_in: "0", duration: "8" },
        { op: "add_clip", id: "whoosh", media: hash("sfx"), stream: "audio", track: 2, start: "4", source_in: "0", duration: "2" },
        { op: "set_gain", clip: "voice", id: "dip", offset: "1", duration: "1", gain_db: -6, ramp: "1/10" },
        { op: "set_gain", clip: "bed", id: "bed", offset: "0", duration: "8", gain_db: -10 },
        { op: "set_fade", clip: "bed", fade_in: "1", fade_out: "1" },
        { op: "set_fade", clip: "whoosh", fade_in: "1/2" },
        // 0.16.0: the whole clip's level, on top of its fade.
        { op: "set_clip_gain", clip: "whoosh", gain_db: -9 },
        // 0.50.0: its level by keys, and the gain above then isn't heard. One key lies between two frames.
        { op: "add_clip", id: "swell", media: hash("sfx"), stream: "audio", track: 3, start: "1", source_in: "0", duration: "6" },
        { op: "set_clip_gain", clip: "swell", gain_db: -20 },
        { op: "set_keyframes", clip: "swell", property: "gain", keys: [{ at: "1/2", value: -30, ease: "linear" }, { at: "201/100", value: 3, ease: "smooth" }, { at: "4", value: -18, ease: "spring" }] },
        { op: "set_duck", track: 1, by: ["dialogue"], depth_db: -12, attack: "1/5", recovery: "1/2" },
        // 0.18.0: a track's fader and the master level, on top of everything above.
        { op: "set_track", track: 1, gain_db: -4.5 },
        { op: "set_master_gain", gain_db: -2 },
      ],
    });

    // What the viewer plays: the project as the app maps it.
    const project: Project = await client.openProject(created.id);
    const seq = project.sequence;
    expect(seq.clips.find((c) => c.id === "whoosh")!.levels?.gainDb).toBe(-9);
    expect(seq.tracks.find((t) => t.id === "A2")!.gainDb).toBe(-4.5);
    expect(seq.masterGainDb).toBe(-2);
    // The viewer puts the master level on its master node: the same one factor on every stem.
    const master = masterAmp(seq);
    const source = wavLeft(await fs.readFile(`${root}/media/voice.wav`));
    const tone = rms(source, 0, source.length);

    const WINDOW = MIX_RATE / 20;
    const misses: string[] = [];
    let compared = 0;
    for (const [k, clipId] of [[0, "voice"], [1, "bed"], [2, "whoosh"], [3, "swell"]] as const) {
      await mcp.callTool("render_audio", { project: created.id, start: "0", end: "8", tracks: [k], output: `stem-${k}.wav` });
      const stem = wavLeft(await fs.readFile(`${root}/stem-${k}.wav`));
      const clip = seq.clips.find((c) => c.id === clipId)!;
      for (let from = 0; from + WINDOW <= stem.length; from += WINDOW) {
        let sq = 0;
        for (let n = from; n < from + WINDOW; n++) sq += (levelAt(seq, clip, (n + 0.5) / MIX_RATE) * master) ** 2;
        const want = db(tone * Math.sqrt(sq / WINDOW));
        const got = db(rms(stem, from, from + WINDOW));
        if (want < -80 && got < -80) continue;
        compared++;
        if (Math.abs(want - got) > 0.5) misses.push(`${clipId} @${(from / MIX_RATE).toFixed(2)} s: preview ${want.toFixed(2)} dB, engine ${got.toFixed(2)} dB`);
      }
    }
    mcp.close();
    expect(misses).toEqual([]);
    // Voice 3 s, bed 8 s, whoosh 2 s of 50 ms windows: nothing was skipped by accident.
    expect(compared).toBe((3 + 8 + 2 + 6) * 20);
  });
});
