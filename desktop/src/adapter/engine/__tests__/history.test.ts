import { EngineClient } from "../engineClient";
import type { EngineClip, EngineStatus } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const M = "a".repeat(64);
const clip = (id: string, start: string): EngineClip => ({ id, media: M, stream: "video", track: 0, start, source_in: "0", duration: "1" });

/** An engine where an agent commits right after the first project_status read. */
function engine() {
  const t = new FakeTransport();
  let head = 1;
  let clips = [clip("mine", "0")];
  let reads = 0;
  const status = (): EngineStatus => ({
    contract: "0.23.0",
    revision: head,
    head_revision: head,
    state_hash: String(head),
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips } },
    media: [{ hash: M, name: "a.mp4", path: "media/a.mp4", bytes: 1, video: { width: 320, height: 240, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
    branches: [{ name: "main", tip: head, can_undo: true, can_redo: false, undo_label: head === 1 ? "Mine" : "Agent's" }],
  });
  const applied: Record<string, unknown>[] = [];
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    const args = (msg.params?.arguments ?? {}) as Record<string, unknown>;
    if (name === "project_status") {
      const out = status();
      if (++reads === 1) {
        // The agent's edit lands after the user's view was read.
        head = 2;
        clips = [...clips, clip("agents", "2")];
      }
      return toolResult(msg.id!, out);
    }
    if (name === "edit_apply") {
      applied.push(args);
      if (args.expected_revision !== head) {
        return toolResult(msg.id!, { error: { code: "stale_revision", message: "stale", head_revision: head } }, true);
      }
      return toolResult(msg.id!, { revision: head + 1, parent: head, state_hash: "x", retried: false });
    }
    return undefined;
  };
  return { t, applied, reads: () => reads };
}

describe("history state never moves the head past the timeline on screen", () => {
  it("answers from the read that produced the timeline, so the next edit is still stale-checked", async () => {
    const { t, applied, reads } = engine();
    const client = new EngineClient(t, "/ws");
    const project = await client.openProject("p.toma");
    expect(project.sequence.clips.map((c) => c.id)).toEqual(["mine"]);
    // As enterProject does, right after opening.
    expect(await client.historyState("p.toma")).toEqual({ canUndo: true, canRedo: false, undoLabel: "Mine" });
    expect(reads()).toBe(1);
    // The user's move was planned on head 1; the agent's commit makes it stale.
    await expect(client.applyEdit("p.toma", { type: "move", clipIds: ["mine"], delta: 3 })).rejects.toMatchObject({ code: "stale_revision" });
    expect(applied[0]).toMatchObject({ expected_revision: 1 });
  });
});
