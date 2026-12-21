import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { windowSamples } from "../previewAudio";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Scheduled preview audio (0046): windows from the preview engine, joined end to end, are the bytes render_audio
 * writes for the same range and tracks. Runs with TOMADA_MCP set and ffmpeg on PATH.
 */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  readFile(p: string): Promise<Uint8Array>;
  realpath(p: string): Promise<string>;
  access(p: string): Promise<void>;
}

/** Interleaved stereo float32 samples of a .wav's data chunk. */
function wavStereo(bytes: Uint8Array): Float32Array {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at: number) => String.fromCharCode(...bytes.subarray(at, at + 4));
  let at = 12;
  while (at + 8 <= bytes.length) {
    const size = view.getUint32(at + 4, true);
    if (tag(at) === "fmt ") expect(view.getUint16(at + 10, true)).toBe(2);
    if (tag(at) === "data") {
      const out = new Float32Array(size / 4);
      for (let i = 0; i < out.length; i++) out[i] = view.getFloat32(at + 8 + i * 4, true);
      return out;
    }
    at += 8 + size + (size % 2);
  }
  throw new Error("no data chunk");
}

describe.skipIf(!BIN)("scheduled preview audio windows (TOMADA_MCP)", { timeout: 120_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("joins windows into exactly the render_audio bytes, stops at N, and hears only the asked tracks", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-pcm-`));
    await fs.mkdir(`${root}/media`);
    for (const [name, hz] of [["voice", 440], ["music", 220]] as const) {
      const r = cp.spawnSync(
        "ffmpeg",
        ["-loglevel", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${hz}:sample_rate=48000:duration=6`, "-ac", "2", "-c:a", "pcm_f32le", `${root}/media/${name}.wav`],
        { encoding: "utf8" },
      );
      if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
    }
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const exists = (p: string) => fs.access(p).then(() => true, () => false);
    const client = new EngineClient(await spawn(), root, { mediaPresent: exists, now: () => 1, exportEngine: spawn });
    await client.connect();
    const created = await client.createProject({ name: "Pcm", folder: client.defaultFolder });
    const { imported } = await client.importPaths(created.id, [`${root}/media/voice.wav`, `${root}/media/music.wav`]);
    const hash = (name: string) => imported.find((m) => m.name === `${name}.wav`)!.id;

    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: created.id });
    await mcp.callTool("edit_apply", {
      project: created.id,
      expected_revision: head_revision,
      batch_id: "pcm-check",
      ops: [
        { op: "add_clip", id: "voice", media: hash("voice"), stream: "audio", track: 0, start: "0", source_in: "0", duration: "3" },
        // Ends off the window grid: the last window is short.
        { op: "add_clip", id: "bed", media: hash("music"), stream: "audio", track: 1, start: "1", source_in: "0", duration: "27/10" },
        { op: "set_fade", clip: "bed", fade_in: "1/2" },
      ],
    });
    await client.openProject(created.id);

    const both = client.previewAudio(created.id)!;
    expect(both.pin.rate).toBe(48000);
    expect(both.pin.total).toBe(3.7 * 48000);
    const W = windowSamples(both.pin.rate);
    const joined = async (pin: typeof both.pin) => {
      const out = new Float32Array(pin.total * 2);
      let hash: string | undefined;
      for (let a = 0; a < pin.total; ) {
        const w = await both.engine.window(pin, a, W, hash);
        hash = w.stateHash;
        expect(w.exact).toBe(true);
        for (let i = 0; i < w.end - w.first; i++) {
          out[(a + i) * 2] = w.left[i]!;
          out[(a + i) * 2 + 1] = w.right[i]!;
        }
        a = w.end;
      }
      return out;
    };
    expect(await both.engine.prewarm(both.pin, 0, 3 * both.pin.rate)).not.toBeNull();
    // A warm while playing survives the next window; a warm while paused gives way to it.
    const kept = both.engine.prewarm(both.pin, W, 3 * both.pin.rate, true);
    await both.engine.window(both.pin, 0, W);
    expect(await kept).not.toBeNull();
    const settled = both.engine.prewarm(both.pin, W, 3 * both.pin.rate);
    await both.engine.window(both.pin, 0, W);
    expect(await settled).toBeNull();

    await mcp.callTool("render_audio", { project: created.id, start: "0", end: "37/10", output: "all.wav" });
    const all = wavStereo(await fs.readFile(`${root}/all.wav`));
    expect(Array.from(await joined(both.pin)).every((v, i) => Object.is(v, all[i]))).toBe(true);
    expect(all.length).toBe(both.pin.total * 2);

    // Never a window at or after N.
    await expect(both.engine.window(both.pin, both.pin.total, W)).rejects.toMatchObject({ code: "invalid_request" });
    // A window from another state is refused, not played.
    await expect(both.engine.window(both.pin, 0, W, "0".repeat(64))).rejects.toMatchObject({ code: "protocol" });

    const voiceOnly = client.previewAudio(created.id, ["A1"])!;
    expect(voiceOnly.pin.tracks).toEqual([0]);
    await mcp.callTool("render_audio", { project: created.id, start: "0", end: "37/10", tracks: [0], output: "voice.wav" });
    const voice = wavStereo(await fs.readFile(`${root}/voice.wav`));
    expect(Array.from(await joined(voiceOnly.pin)).every((v, i) => Object.is(v, voice[i]))).toBe(true);
    mcp.close();
    client.close();
  });
});
