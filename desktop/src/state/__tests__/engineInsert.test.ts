import { ENGINE_CONTRACT } from "../../adapter/engine/engineClient";
import { describe, expect, it } from "vitest";
import { EngineClient } from "../../adapter/engine/engineClient";
import { FakeTransport, initResult, toolResult } from "../../adapter/engine/__tests__/fakeTransport";
import type { EngineClip, EngineMedia, EngineOp, EngineStatus } from "../../adapter/engine/wire";
import { createEditorStore } from "../store";

/*
 * Add at the playhead in engine mode: the store's insertMedia over a real
 * EngineClient, with the engine faked at the MCP line level.
 */

const A = "a".repeat(64);
const H = "b".repeat(64);
const stream = { frame_rate: "30", frames: 120, start: "0", end: "4", codec: "h264" };
const sound = (channels = 2) => ({ sample_rate: 48000, channels, samples: 48000 * 4, start: "0", end: "4", codec: "aac" });
const mediaA: EngineMedia = { hash: A, name: "street.mov", path: "media/street.mov", bytes: 1, video: { width: 320, height: 240, ...stream }, audio: sound() };
const harbor = (channels: number): EngineMedia => ({ hash: H, name: "DocsydeRelaunch.mp4", path: "media/harbor.mp4", bytes: 1, video: { width: 320, height: 240, ...stream }, audio: sound(channels) });

function fakeEngine(harborChannels = 2, notes?: string[]) {
  const t = new FakeTransport();
  let head = 0;
  let clips: EngineClip[] = [
    { id: "s", media: A, stream: "video", track: 0, start: "0", source_in: "0", duration: "2" },
    { id: "s-sound", media: A, stream: "audio", track: 0, start: "0", source_in: "0", duration: "2" },
  ];
  const applied: EngineOp[][] = [];
  const status = (): EngineStatus => ({
    contract: ENGINE_CONTRACT,
    revision: head,
    head_revision: head,
    state_hash: String(head),
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips } },
    media: [mediaA, harbor(harborChannels)],
    branches: [{ name: "main", tip: head, can_undo: head > 0, can_redo: false }],
  });
  t.responder = (msg) => {
    const id = msg.id!;
    if (msg.method === "initialize") return initResult(id);
    const name = msg.params?.name as string;
    const args = (msg.params?.arguments ?? {}) as Record<string, unknown>;
    if (name === "project_status") return toolResult(id, status());
    if (name === "edit_apply") {
      const ops = args.ops as EngineOp[];
      applied.push(ops);
      const bad = ops.findIndex((o) => o.op === "add_clip" && o.media === H && o.stream === "audio" && harborChannels > 2);
      if (bad >= 0) {
        return toolResult(
          id,
          {
            error: {
              code: "invalid_op",
              message: `ops[${bad}]: "DocsydeRelaunch.mp4" has ${harborChannels} audio channels and only mono and stereo can be placed; there is no downmix, so make a stereo copy of the file and import that. Nothing was committed; branch "main" is still at revision ${head}`,
            },
          },
          true,
        );
      }
      for (const o of ops) if (o.op === "add_clip") clips = [...clips, { id: o.id, media: o.media, stream: o.stream, track: o.track, start: o.start, source_in: o.source_in, duration: o.duration }];
      head += 1;
      return toolResult(id, { revision: head, parent: head - 1, state_hash: String(head), retried: false, ...(notes ? { notes } : {}) });
    }
    return toolResult(id, { error: { code: "invalid_request", message: `unknown tool ${name}` } }, true);
  };
  return { t, applied };
}

async function opened(harborChannels?: number, notes?: string[]) {
  const engine = fakeEngine(harborChannels, notes);
  const client = new EngineClient(engine.t, "/work");
  const store = createEditorStore(client);
  await store.getState().openProject("cut.toma");
  return { store, ...engine };
}

describe("commit notes", () => {
  it("shows what the engine changed beyond the edit under Details on its toast", async () => {
    const note = 'trim_clip "s-sound": level change "lift" shortened to 0.5 s .. 2 s';
    const { store } = await opened(2, [note]);
    expect(await store.getState().edit({ type: "trim", clipId: "s-sound", edge: "start", delta: 15 }, "Trimmed the start of street.mov")).toBe(true);
    expect(store.getState().toast).toMatchObject({ text: "Trimmed the start of street.mov", undoable: true, detail: note, detailLabel: "The engine also changed:" });
  });

  it("leaves out what the engine tells an agent, who doesn't see the film: a black edge is no change of the engine's", async () => {
    const bare = 'clip "s" does not fill the frame all the while it moves: from 2.00 s (frame 60) on some of it is bare, at most 12 %, at 3.00 s (frame 90). Make it larger there or move it less, unless that is meant';
    const changed = 'clip "s": level change "lift" shortened to 0.5 s .. 2 s';
    const alone = await opened(2, [bare]);
    expect(await alone.store.getState().edit({ type: "trim", clipId: "s-sound", edge: "start", delta: 15 }, "Trimmed")).toBe(true);
    expect(alone.store.getState().toast).not.toHaveProperty("detail");
    const both = await opened(2, [bare, changed]);
    expect(await both.store.getState().edit({ type: "trim", clipId: "s-sound", edge: "start", delta: 15 }, "Trimmed")).toBe(true);
    expect(both.store.getState().toast).toMatchObject({ detail: changed });
  });

  it("adds no Details when the engine has no notes", async () => {
    const { store } = await opened();
    expect(await store.getState().edit({ type: "trim", clipId: "s-sound", edge: "start", delta: 15 }, "Trimmed")).toBe(true);
    expect(store.getState().toast).not.toHaveProperty("detail");
  });
});

describe("add at the playhead, engine mode", () => {
  it("sends one edit_apply with the picture and its linked sound on the next free tracks, and selects them", async () => {
    const { store, applied } = await opened();
    expect(store.getState().screen).toBe("editor");
    store.getState().seek(0);
    expect(await store.getState().insertAtPlayhead(H)).toBe(true);
    // One batch: one engine revision, so one undo step.
    expect(applied).toHaveLength(1);
    const ops = applied[0]!;
    // An engine that keeps links is told that the two belong together.
    expect(ops.map((o) => o.op).filter((o) => o !== "link_clips")).toEqual(["add_clip", "add_clip"]);
    const [pic, snd] = ops as Extract<EngineOp, { op: "add_clip" }>[];
    // V1 and A1 are busy at 0:00, so both go to the next track (V2, A2), which the engine can add.
    expect([pic!.stream, pic!.track, pic!.start]).toEqual(["video", 1, "0"]);
    expect([snd!.stream, snd!.track]).toEqual(["audio", 1]);
    expect(snd!.id).toBe(`${pic!.id}-sound`);
    expect(store.getState().selectedClipIds.sort()).toEqual([pic!.id, snd!.id].sort());
    expect(store.getState().toast).toMatchObject({ text: "Added DocsydeRelaunch.mp4 at 0:00", undoable: true });
  });

  it("shows the engine's refusal in plain words, with the engine's text as detail, and changes nothing", async () => {
    const { store, applied } = await opened(6);
    const before = store.getState().project!.sequence.clips.length;
    const warn = console.warn;
    const warned: unknown[][] = [];
    console.warn = (...a: unknown[]) => void warned.push(a);
    try {
      expect(await store.getState().insertAtPlayhead(H)).toBe(false);
    } finally {
      console.warn = warn;
    }
    expect(applied).toHaveLength(1);
    expect(store.getState().project!.sequence.clips.length).toBe(before);
    expect(store.getState().selectedClipIds).toEqual([]);
    const toast = store.getState().toast!;
    expect(toast.text).toBe("DocsydeRelaunch.mp4 can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
    expect(toast.undoable).toBe(false);
    expect(toast.detail).toMatch(/^ops\[1\]: "DocsydeRelaunch\.mp4" has 6 audio channels.*revision 0$/);
    expect(warned.some((w) => w.join(" ").includes("6 audio channels"))).toBe(true);
  });
});
