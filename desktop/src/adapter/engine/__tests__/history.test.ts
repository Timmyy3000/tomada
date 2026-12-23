import { ENGINE_CONTRACT } from "../engineClient";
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
    contract: ENGINE_CONTRACT,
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
    // Undo goes no further back than this, so it names nothing yet.
    expect(await client.historyState("p.toma")).toEqual({ canUndo: true, canRedo: false });
    expect(reads()).toBe(1);
    // The user's move was planned on head 1; the agent's commit makes it stale.
    await expect(client.applyEdit("p.toma", { type: "move", clipIds: ["mine"], delta: 3 })).rejects.toMatchObject({ code: "stale_revision" });
    expect(applied[0]).toMatchObject({ expected_revision: 1 });
  });
});

describe("asset durations follow a frame-rate change", () => {
  it("recounts every asset in frames of the new rate after the edit, the undo and the redo", async () => {
    const t = new FakeTransport();
    let head = 1;
    let rate = "30";
    const status = (): EngineStatus => ({
      contract: ENGINE_CONTRACT,
      revision: head,
      head_revision: head,
      state_hash: String(head),
      state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: rate, audio_rate: 48000, clips: [clip("c", "0")] } },
      // Ten seconds: 300 frames at 30 fps, 600 at 60.
      media: [{ hash: M, name: "a.mp4", path: "media/a.mp4", bytes: 1, video: { width: 320, height: 240, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
      branches: [{ name: "main", tip: head, can_undo: true, can_redo: true }],
    });
    t.responder = (msg) => {
      if (msg.method === "initialize") return initResult(msg.id!);
      const name = msg.params?.name as string;
      if (name === "project_status") return toolResult(msg.id!, status());
      const to = { edit_apply: "60", edit_undo: "30", edit_redo: "60" }[name];
      if (to === undefined) return undefined;
      rate = to;
      head++;
      return toolResult(msg.id!, { revision: head, parent: head - 1, state_hash: String(head), retried: false });
    };
    const client = new EngineClient(t, "/ws");
    await client.openProject("p.toma");
    const edited = await client.applyEdit("p.toma", { type: "settings", patch: { rate: "60" } });
    expect(edited.media?.[0]?.duration).toBe(600);
    expect((await client.undo("p.toma"))?.media?.[0]?.duration).toBe(300);
    expect((await client.redo("p.toma"))?.media?.[0]?.duration).toBe(600);
  });
});

describe("where Undo stops", () => {
  /** One project at a time at p.toma, with a revision for every edit. */
  function engineAt(start: number, history?: (id: number) => unknown) {
    const t = new FakeTransport();
    let head = start;
    const status = (): EngineStatus => ({
      contract: ENGINE_CONTRACT,
      revision: head,
      head_revision: head,
      state_hash: `${start}-${head}`,
      state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [clip("c", "0")] } },
      media: [],
      branches: [{ name: "main", tip: head, can_undo: head > 0, can_redo: false }],
    });
    t.responder = (msg) => {
      if (msg.method === "initialize") return initResult(msg.id!);
      const name = msg.params?.name as string;
      if (name === "project_create") head = 0;
      if (name === "project_create" || name === "project_status") return toolResult(msg.id!, status());
      if (name === "history_list" && history) return history(msg.id!);
      if (name !== "edit_apply" && name !== "edit_undo") return undefined;
      head++;
      return toolResult(msg.id!, { revision: head, parent: head - 1, undone_revision: head - 1, state_hash: `${start}-${head}`, retried: false });
    };
    return Object.assign(new EngineClient(t, "/ws"), { elsewhere: (n: number) => (head += n) });
  }
  const mute = { type: "track", trackId: "A1", patch: { muted: true } } as const;

  it("is the opening of this project, not of one that was at its path before", async () => {
    const client = engineAt(5);
    await client.openProject("p.toma");
    expect(await client.undo("p.toma")).toBeNull();
    await client.createProject({ name: "p", folder: "/ws" });
    await client.applyEdit("p.toma", mute);
    expect(await client.undo("p.toma")).not.toBeNull();
    expect(await client.undo("p.toma")).toBeNull();
  });

  it("doesn't fail with a history that can't be read", async () => {
    const client = engineAt(5, (id) => toolResult(id, { error: { code: "io", message: "The disk didn’t answer" } }, true));
    await client.openProject("p.toma");
    client.showing("p.toma");
    expect(await client.readHistory("p.toma")).toMatchObject({ canUndo: true });
    // At the opening it stops all the same.
    expect(await client.undo("p.toma")).toBeNull();
    // An agent's edit, of which nothing more is known than that it was made.
    client.elsewhere(2);
    await client.openProject("p.toma");
    expect(await client.undo("p.toma")).toMatchObject({ undone: { agent: false } });
  });

  it("offers no undo of a setting only the app holds: there is no revision to take back", async () => {
    const client = engineAt(5);
    await client.openProject("p.toma");
    expect(await client.applyEdit("p.toma", { type: "track", trackId: "V1", patch: { color: "rose" } })).toMatchObject({ local: true });
    expect((await client.applyEdit("p.toma", mute)).local).toBeUndefined();
  });
});

describe("the History panel's steps", () => {
  function engine(answer: (name: string, args: Record<string, unknown>) => unknown) {
    const t = new FakeTransport();
    const calls: [string, Record<string, unknown>][] = [];
    t.responder = (msg) => {
      if (msg.method === "initialize") return initResult(msg.id!);
      const [name, args] = [msg.params?.name as string, (msg.params?.arguments ?? {}) as Record<string, unknown>];
      if (name === "project_status") {
        const status = { contract: ENGINE_CONTRACT, revision: 4, head_revision: 4, state_hash: "x", state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [clip("c", "0")] } }, media: [], branches: [{ name: "main", tip: 4, can_undo: true, can_redo: false }] };
        return toolResult(msg.id!, status);
      }
      calls.push([name, args]);
      const out = answer(name, args) as { error?: unknown } | undefined;
      return out && toolResult(msg.id!, out, !!out.error);
    };
    return { client: new EngineClient(t, "/ws", { newId: () => "n" }), calls };
  }

  it("come a page at a time, each with what it answers and when it was made", async () => {
    const { client, calls } = engine(() => ({
      branch: "main",
      total: 5,
      next: 1,
      steps: [
        { revision: 4, parent: 3, kind: "edit", restores: 1, batch_id: "b", author: "tomada-desktop", at: "2026-12-22T17:03:11.250Z", changes: { video_clips: { removed: 2 } } },
        { revision: 3, parent: 2, kind: "redo", redoes: 2, label: "A" },
        { revision: 2, parent: 1, kind: "undo", undoes: 1, label: "A" },
        { revision: 1, parent: 0, kind: "edit", label: "A", author: "claude-code" },
      ],
    }));
    expect(await client.historyPage("p.toma", 5)).toEqual({
      next: 1,
      rows: [
        { id: 4, parent: 3, kind: "edit", of: 1, author: "tomada-desktop", at: Date.UTC(2026, 11, 22, 17, 3, 11, 250), changes: { video_clips: { removed: 2 } } },
        { id: 3, parent: 2, kind: "redo", of: 2, label: "A" },
        { id: 2, parent: 1, kind: "undo", of: 1, label: "A" },
        { id: 1, parent: 0, kind: "edit", label: "A", author: "claude-code" },
      ],
    });
    expect(calls).toEqual([["history_list", { project: "p.toma", limit: 100, before: 5 }]]);
  });

  it("are gone back to with one step of the engine's own, and not when all is like that already", async () => {
    let answer: object = { revision: 5, restored_revision: 1, state_hash: "y" };
    const { client, calls } = engine((name) => (name === "edit_undo" ? answer : undefined));
    expect(await client.goTo("p.toma", 1)).toMatchObject({ canUndo: true });
    expect(calls.at(-1)).toEqual(["edit_undo", { project: "p.toma", expected_revision: 4, to: 1, batch_id: "n" }]);
    answer = { revision: 4, restored_revision: 1, state_hash: "y", retried: false, notes: ["nothing changed"] };
    expect(await client.goTo("p.toma", 1)).toBeNull();
    answer = { error: { code: "invalid_op", message: "going back to 1 changes nothing" } };
    expect(await client.goTo("p.toma", 1)).toBeNull();
    answer = { error: { code: "stale_revision", message: "stale", head_revision: 6 } };
    await expect(client.goTo("p.toma", 1)).rejects.toMatchObject({ code: "stale_revision" });
  });
});
