import { EngineClient } from "../engineClient";
import type { EngineAudioTrack, EngineClip, EngineStatus } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const M = "a".repeat(64);
const sound = (id: string, track: number): EngineClip => ({ id, media: M, stream: "audio", track, start: "0", source_in: "0", duration: "1" });

/** An engine that applies set_track and remove_clip, with one undo step, and lets the test commit as another client. */
function engine(audio: EngineAudioTrack[], clips: EngineClip[]) {
  const t = new FakeTransport();
  const state = { head: 1, audio, clips };
  let undo: (() => void) | null = null;
  const applied: Record<string, unknown>[] = [];
  const status = (): EngineStatus => ({
    contract: "0.16.0",
    revision: state.head,
    head_revision: state.head,
    state_hash: String(state.head),
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: state.clips, audio_tracks: state.audio } },
    media: [{ hash: M, name: "a.wav", path: "media/a.wav", bytes: 1, audio: { sample_rate: 48000, channels: 2, samples: 480000, start: "0", end: "10", codec: "pcm" } }],
    branches: [{ name: "main", tip: state.head, can_undo: undo !== null, can_redo: false }],
  } as EngineStatus);
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    const args = (msg.params?.arguments ?? {}) as { ops?: Record<string, unknown>[] };
    if (name === "project_status") return toolResult(msg.id!, status());
    if (name === "edit_apply") {
      applied.push(args);
      const before = structuredClone({ audio: state.audio, clips: state.clips });
      for (const op of args.ops ?? []) {
        if (op.op === "set_track") state.audio = state.audio.map((a) => (a.track === op.track ? { ...a, ...(op.solo === undefined ? {} : { solo: op.solo as boolean }) } : a));
        if (op.op === "remove_clip") state.clips = state.clips.filter((c) => c.id !== op.id);
      }
      undo = () => Object.assign(state, before);
      state.head++;
      return toolResult(msg.id!, { revision: state.head, parent: state.head - 1, state_hash: "x", retried: false });
    }
    if (name === "edit_undo") {
      undo?.();
      undo = null;
      state.head++;
      return toolResult(msg.id!, { revision: state.head });
    }
    return undefined;
  };
  return { t, state, applied };
}

const soloed = (p: { sequence: { tracks: { id: string; soloed: boolean }[] } }, id: string) => p.sequence.tracks.find((x) => x.id === id)?.soloed;

describe("solo the engine stored (0.16 still renders it)", () => {
  it("shows it, and turning it off clears it in the engine as one undoable edit", async () => {
    const { t, state, applied } = engine([{ track: 0, role: "audio", muted: false, solo: true }], [sound("s", 0)]);
    const client = new EngineClient(t, "/ws");
    expect(soloed(await client.openProject("p.toma"), "A1")).toBe(true);
    // Opening never writes.
    expect(applied).toHaveLength(0);
    const off = await client.applyEdit("p.toma", { type: "track", trackId: "A1", patch: { soloed: false } });
    expect(applied[0]!.ops).toEqual([{ op: "set_track", track: 0, solo: false }]);
    expect(state.audio[0]!.solo).toBe(false); // what an export reads
    expect(soloed(off, "A1")).toBe(false);
    // Undo brings the engine's solo back, and the app shows it: no held "off" hides it.
    await client.undo("p.toma");
    expect(soloed(await client.openProject("p.toma"), "A1")).toBe(true);
  });

  it("a new solo stays the app's: nothing is sent", async () => {
    const { t, applied } = engine([{ track: 0, role: "audio", muted: false, solo: false }], [sound("s", 0)]);
    const client = new EngineClient(t, "/ws");
    await client.openProject("p.toma");
    expect(soloed(await client.applyEdit("p.toma", { type: "track", trackId: "A1", patch: { soloed: true } }), "A1")).toBe(true);
    expect(soloed(await client.applyEdit("p.toma", { type: "track", trackId: "A1", patch: { soloed: false } }), "A1")).toBe(false);
    expect(applied).toHaveLength(0);
  });
});

describe("a removed track's held settings go with it", () => {
  it("solo, hide, lock and colour don't carry to a track re-added with the same id", async () => {
    const { t, state } = engine([], [sound("s1", 0), sound("s2", 1)]);
    const client = new EngineClient(t, "/ws");
    await client.openProject("p.toma");
    await client.applyEdit("p.toma", { type: "track", trackId: "A2", patch: { soloed: true, hidden: true, locked: true, color: "teal" } });
    await client.applyEdit("p.toma", { type: "track", trackId: "A2", patch: { locked: false } });
    await client.applyEdit("p.toma", { type: "removeTrack", trackId: "A2" });
    expect(state.clips.map((c) => c.id)).toEqual(["s1"]);
    // Another client puts sound on A2 again.
    state.clips = [...state.clips, sound("s3", 1)];
    state.head++;
    const a2 = (await client.openProject("p.toma")).sequence.tracks.find((x) => x.id === "A2")!;
    expect(a2).toMatchObject({ soloed: false, hidden: false, locked: false, color: null });
  });
});
