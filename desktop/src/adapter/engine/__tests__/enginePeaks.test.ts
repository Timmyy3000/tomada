import { ENGINE_CONTRACT } from "../engineClient";
import { levelAt } from "../../../features/media/peaks";
import { enginePeaks } from "../../peakSource";
import { EngineClient } from "../engineClient";
import type { EngineStatus } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

/*
 * 0.26 media_peaks: the waveform reads its levels from the engine at the file's full rate, not from a decode in the UI.
 * The levels start at the file's source_start; a clip's source time counts from the file's zero.
 */
const M = "a".repeat(64);
const base64 = (values: number[]) => btoa(String.fromCharCode(...new Uint8Array(Int16Array.from(values).buffer)));

function engine(peaks: Record<string, unknown>) {
  const t = new FakeTransport();
  const asked: unknown[] = [];
  let head = 1;
  const status = (): EngineStatus => ({
    contract: ENGINE_CONTRACT,
    revision: head,
    head_revision: head,
    state_hash: "1",
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] } },
    media: [{ hash: M, name: "voice.wav", path: "media/voice.wav", bytes: 1, audio: { sample_rate: 48000, channels: 1, samples: 4800, start: "0", end: "1/10", codec: "pcm_s16le" } }],
    branches: [{ name: "main", tip: 1, can_undo: false, can_redo: false }],
  });
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    if (name === "project_status") return toolResult(msg.id!, status());
    if (name === "edit_apply") {
      head++;
      return toolResult(msg.id!, { revision: head, parent: head - 1, state_hash: String(head), retried: false });
    }
    if (name === "media_peaks") {
      asked.push(msg.params?.arguments);
      return toolResult(msg.id!, peaks);
    }
    return undefined;
  };
  return { t, asked };
}

describe("waveform levels from the engine (media_peaks)", () => {
  it("opening a project points each sound file's waveform at the engine, which answers 1000 levels a second", async () => {
    const { t, asked } = engine({ has_audio: true, bins_per_second: 1000, source_start: "4/25", peaks: base64([0, 16384, 32767, -1]) });
    const client = new EngineClient(t, "/ws", { mediaUrl: (abs) => `asset://${abs}` });
    const project = await client.openProject("p.toma");
    const url = project.media[0]!.url!;
    const peaks = await enginePeaks.get(url)!();
    expect(asked).toEqual([{ project: "p.toma", media: M }]);
    expect(peaks.rate).toBe(1000);
    expect(Array.from(peaks.peak)).toEqual([0, 16384, 32767, -1]);
    expect(peaks.start).toBeCloseTo(0.16, 9);
    // Source time 0.161 s is the second level, 1 ms after the file's first sample at 0.16 s.
    expect(levelAt(peaks, 0.1611, 0.1619)).toBeCloseTo(16384 / 32767, 6);
    expect(levelAt(peaks, 0.1621, 0.1629)).toBeCloseTo(1, 6);
  });

  it("a file the engine finds no sound in has no waveform, rather than a made-up one", async () => {
    const { t } = engine({ has_audio: false, bins_per_second: 1000, note: "No audio stream." });
    const client = new EngineClient(t, "/ws", { mediaUrl: (abs) => `asset://${abs}` });
    const project = await client.openProject("p.toma");
    await expect(enginePeaks.get(project.media[0]!.url!)!()).rejects.toMatchObject({ message: "No audio stream." });
  });

  it("decodes in an engine of its own, so an edit issued while a decode runs is not held behind it", async () => {
    const { t } = engine({});
    const side = new FakeTransport();
    side.responder = (msg) => (msg.method === "initialize" ? initResult(msg.id!) : undefined); // the decode never ends
    const client = new EngineClient(t, "/ws", { mediaUrl: (abs) => `asset://${abs}`, exportEngine: async () => side });
    const project = await client.openProject("p.toma");
    const decoding = enginePeaks.get(project.media[0]!.url!)!();
    await vi.waitFor(() => expect(side.sent.some((m) => m.params?.name === "media_peaks")).toBe(true));
    await client.applyEdit(project.id, { type: "master", gainDb: 3 });
    expect(t.sent.some((m) => m.params?.name === "edit_apply")).toBe(true);
    expect(t.sent.some((m) => m.params?.name === "media_peaks")).toBe(false);
    void decoding.catch(() => {});
    client.close();
    await vi.waitFor(() => expect(side.closed).toBe(true));
  });

  it("starts no engine for a decode asked after close()", async () => {
    const { t } = engine({});
    const spawner = vi.fn(async () => new FakeTransport());
    const client = new EngineClient(t, "/ws", { exportEngine: spawner });
    const project = await client.openProject("p.toma");
    client.close();
    await expect(client.mediaPeaks("p.toma", project.media[0]!.id)).rejects.toMatchObject({ code: "cancelled" });
    expect(spawner).not.toHaveBeenCalled();
  });

  it("draws nothing before the file's first sample", () => {
    const peaks = { rate: 1000, peak: Int16Array.from([32767, 32767]), start: 0.16 };
    expect(levelAt(peaks, 0.1, 0.15)).toBe(0);
    expect(levelAt(peaks, 0.1, 0.16)).toBe(0);
    expect(levelAt(peaks, 0.15, 0.1605)).toBeCloseTo(1, 6);
  });
});
