import { EngineClient } from "../engineClient";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * 0.26 media_peaks against the real engine: a 2 s tone at ffmpeg's default 1/8 amplitude comes back as 1000 levels a
 * second, each near 1/8 of full scale. Runs with TOMADA_MCP set and ffmpeg on PATH.
 */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("waveform levels against the engine (TOMADA_MCP)", { timeout: 120_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("reads a sound file's peaks at 1000 a second", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-peaks-`));
    await fs.mkdir(`${root}/media`);
    const r = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2", `${root}/media/tone.wav`], { encoding: "utf8" });
    if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const created = await client.createProject({ name: "Peaks", folder: client.defaultFolder });
    const { imported } = await client.importPaths(created.id, [`${root}/media/tone.wav`]);

    const peaks = await client.mediaPeaks(created.id, imported[0]!.id);
    expect(peaks.rate).toBe(1000);
    expect(Math.abs(peaks.peak.length - 2000)).toBeLessThanOrEqual(2);
    const levels = Array.from(peaks.peak.subarray(10, -10), (v) => Math.abs(v) / 32767);
    expect(Math.min(...levels)).toBeGreaterThan(0.1);
    expect(Math.max(...levels)).toBeLessThan(0.15);
    expect(peaks.start ?? 0).toBe(0);
  });
});
