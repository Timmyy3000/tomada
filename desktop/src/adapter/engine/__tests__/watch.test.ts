import { ENGINE_CONTRACT } from "../engineClient";
import { EngineClient } from "../engineClient";
import type { EngineClip, EngineMoment, EngineStatus, TimelineDiff } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const M = "a".repeat(64);
const N = "b".repeat(64);
const clip = (id: string, start: string): EngineClip => ({ id, media: M, stream: "video", track: 0, start, source_in: "0", duration: "1" });
const media = (hash: string, name: string) => ({
  hash,
  name,
  path: `media/${name}`,
  bytes: 1,
  video: { width: 320, height: 240, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" },
});

/** An engine at head 1 holding clips a and b, that answers project_watch and timeline_diff. */
function engine(diff: Partial<TimelineDiff> = {}, moments: EngineMoment[] = []) {
  const t = new FakeTransport();
  const calls: string[] = [];
  let watchRevision = 1;
  const fail = { diff: 0, status: 0 };
  /** What history_list tells, the newest first. */
  const told: { steps?: object[] } = {};
  /** What is at the path: another film once one was put there. */
  const film = { head: 1, hash: "1", clips: [clip("a", "0"), clip("b", "1")] };
  const status = (): EngineStatus => ({
    contract: ENGINE_CONTRACT,
    revision: film.head,
    head_revision: film.head,
    state_hash: film.hash,
    state: { canvas: { width: 1920, height: 1080 }, ...(moments.length ? { moments } : {}), timeline: { frame_rate: "30", audio_rate: 48000, clips: film.clips } },
    media: [media(M, "a.mp4")],
    branches: [{ name: "main", tip: film.head, can_undo: false, can_redo: false }],
  });
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    calls.push(name);
    const refuse = () => toolResult(msg.id!, { error: { code: "io", message: "timed out" } }, true);
    if (name === "project_status") return fail.status-- > 0 ? refuse() : toolResult(msg.id!, status());
    if (name === "project_watch") return toolResult(msg.id!, { project: "p.toma", branch: "main", revision: watchRevision });
    if (name === "project_unwatch") return toolResult(msg.id!, {});
    if (name === "history_list" && told.steps) return toolResult(msg.id!, told);
    if (name === "timeline_diff") {
      if (fail.diff-- > 0) return refuse();
      const out: TimelineDiff = {
        from: 1,
        to: 3,
        state_hash: "3",
        clips: { added: [clip("c", "2")], changed: [clip("a", "5")], removed: ["b"] },
        audio_tracks: { changed: [], removed: [] },
        tracks: {},
        sections: [],
        ...diff,
      };
      return toolResult(msg.id!, out);
    }
    return undefined;
  };
  const revision = (revision: number, own = false, author: string | null = "an agent", previous = revision - 1) =>
    t.emit({
      jsonrpc: "2.0",
      method: "notifications/tomada/revision",
      params: { project: "p.toma", branch: "main", revision, state_hash: String(revision), previous_revision: previous, can_undo: true, can_redo: false, undo_label: "Agent's", redo_label: null, ...(author === null ? {} : { author }), own },
    });
  const replaced = (head: number) => {
    Object.assign(film, { head, hash: `other ${head}`, clips: [clip("new", "0")] });
    t.emit({ jsonrpc: "2.0", method: "notifications/tomada/revision", params: { project: "p.toma", branch: "main", revision: head, state_hash: film.hash, previous_revision: 1, can_undo: true, can_redo: false, own: false, replaced: true, author: "claude-code" } });
  };
  return { t, calls, fail, told, film, replaced, revision, setWatchRevision: (r: number) => (watchRevision = r) };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

async function watched(diff?: Partial<TimelineDiff>, moments?: EngineMoment[]) {
  const e = engine(diff, moments);
  const client = new EngineClient(e.t, "/ws");
  await client.openProject("p.toma");
  const changed = vi.fn();
  const ended = vi.fn();
  client.showing("p.toma");
  const stop = client.watchChanges("p.toma", changed, ended);
  await settle();
  e.calls.length = 0;
  return { ...e, client, changed, ended, stop };
}

describe("live refresh (project_watch)", () => {
  it("answers changedElsewhere from the notices with no read, and catches up with timeline_diff", async () => {
    const { client, calls, revision, changed } = await watched();
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    revision(3);
    expect(changed).toHaveBeenCalledTimes(1);
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    expect(calls).toEqual([]);

    const project = await client.openProject("p.toma");
    // The second only as no notice told of step 2: whose it was.
    expect(calls).toEqual(["timeline_diff", "history_list"]);
    expect(project.sequence.clips.map((c) => [c.id, c.start])).toEqual(expect.arrayContaining([["a", 150], ["c", 60]]));
    expect(project.sequence.clips.map((c) => c.id)).not.toContain("b");
    expect(await client.historyState("p.toma")).toEqual({ canUndo: true, canRedo: false, undoLabel: "Agent's" });
    expect(await client.changedElsewhere("p.toma")).toBe(false);
  });

  it("reads the project whole when it has moments: an older engine doesn't say that one has changed", async () => {
    const moments: EngineMoment[] = [{ id: "boom", at: "1" }];
    const { client, revision } = await watched({}, moments);
    moments[0] = { id: "boom", at: "1", follows: { cut: { clip: "a", edge: "end" } } };
    revision(3);
    expect((await client.openProject("p.toma")).sequence.moments).toEqual([expect.objectContaining({ id: "boom", follows: expect.stringMatching(/^the end of/) })]);
  });

  it("says who made what it brought, and only when that is known of every step", async () => {
    const brought = async (tell: (e: Awaited<ReturnType<typeof watched>>) => void) => {
      const e = await watched();
      tell(e);
      await e.client.openProject("p.toma");
      return e.client.broughtBy("p.toma");
    };
    expect(await brought((e) => (e.revision(2, false, "claude-code"), e.revision(3, false, "codex")))).toEqual([{ revision: 3, author: "codex" }, { revision: 2, author: "claude-code" }]);
    // This app's own in between is no one else's.
    expect(await brought((e) => (e.revision(2, true, "tomada-desktop"), e.revision(3, false, "codex")))).toEqual([{ revision: 3, author: "codex" }]);
    // Two commits in one notice, which names one maker; and one that names nobody.
    expect(await brought((e) => e.revision(3, false, "codex", 1))).toBeUndefined();
    expect(await brought((e) => (e.revision(2, false, null), e.revision(3, false, "codex")))).toBeUndefined();
    // The history knows it: an undo of a whole request makes several steps in one call.
    const told = (steps: object[]) => brought((e) => ((e.told.steps = steps), e.revision(3, false, "claude-code", 1)));
    const [third, second] = [{ revision: 3, parent: 2, kind: "undo", author: "claude-code" }, { revision: 2, parent: 1, kind: "undo", author: "claude-code" }];
    expect(await told([third, second])).toEqual([{ revision: 3, author: "claude-code" }, { revision: 2, author: "claude-code" }]);
    expect(await told([third, { ...second, author: "tomada-desktop" }])).toEqual([{ revision: 3, author: "claude-code" }]);
    expect(await told([third, { ...second, author: undefined }])).toBeUndefined();
    // Not back to where the film was.
    expect(await told([third])).toBeUndefined();
    // Asked on a timer, without notices.
    const e = await watched();
    e.stop();
    await e.client.openProject("p.toma");
    expect(e.client.broughtBy("p.toma")).toBeUndefined();
  });

  it("doesn't give a step that came after the read to the one before", async () => {
    const { client, calls, revision } = await watched();
    revision(2, false, "claude-code");
    revision(3, false, "claude-code");
    const reading = client.openProject("p.toma");
    while (!calls.includes("timeline_diff")) await Promise.resolve();
    revision(4, false, "codex");
    await reading;
    expect(client.broughtBy("p.toma")?.map((s) => s.author)).toEqual(["claude-code", "claude-code"]);
    expect(await client.changedElsewhere("p.toma")).toBe(true);
  });

  it("shows another film that took the file's place, whatever its number of steps, and knows nothing of the last one's", async () => {
    for (const head of [1, 7]) {
      const { client, calls, replaced, changed, told } = await watched();
      expect(client.livePicture("p.toma")).toEqual({ project: "p.toma", revision: 1 });
      told.steps = [{ revision: head, parent: 1, author: "claude-code" }];
      replaced(head);
      expect(changed).toHaveBeenCalledTimes(1);
      expect(await client.changedElsewhere("p.toma")).toBe(true);
      const project = await client.openProject("p.toma");
      expect(calls).toEqual(["project_status"]);
      expect(project.sequence.clips.map((c) => c.id)).toEqual(["new"]);
      // The same place in it is another picture, no step in it is news of an agent's, and there is nothing of it to undo.
      expect(client.livePicture("p.toma")).toEqual({ project: "p.toma", revision: head, copy: 1 });
      expect(client.broughtBy("p.toma")).toBeUndefined();
      expect(await client.undo("p.toma")).toBeNull();
      expect(await client.changedElsewhere("p.toma")).toBe(false);
    }
  });

  it("sees such a film without a watch too, by its state", async () => {
    const { client, film, stop } = await watched();
    stop();
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    Object.assign(film, { hash: "other", clips: [clip("new", "0")] });
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    await client.openProject("p.toma");
    expect(client.livePicture("p.toma")).toMatchObject({ copy: 1 });
    expect(await client.changedElsewhere("p.toma")).toBe(false);
  });

  it("skips its own commits and notices it has already applied", async () => {
    const { client, revision, changed } = await watched();
    revision(2, true);
    revision(1);
    expect(changed).toHaveBeenCalledTimes(1); // the stale one still wakes the app, which then finds nothing
    expect(await client.changedElsewhere("p.toma")).toBe(false);
  });

  it("reads project_status when the diff resets or another section changed", async () => {
    for (const diff of [{ reset: true }, { sections: ["canvas"] }]) {
      const { client, calls, revision } = await watched(diff);
      revision(3);
      const project = await client.openProject("p.toma");
      expect(calls).toEqual(["timeline_diff", "project_status"]);
      expect(project.sequence.clips.map((c) => c.id)).toEqual(["a", "b"]);
    }
  });

  it("reads the whole project when the diff fails, and asks again by itself when that read fails too", async () => {
    const { client, calls, fail, revision, changed } = await watched();
    revision(3);
    fail.diff = 1;
    const project = await client.openProject("p.toma");
    expect(calls).toEqual(["timeline_diff", "project_status"]);
    expect(project.sequence.clips.map((c) => c.id)).toEqual(["a", "b"]);

    vi.useFakeTimers();
    try {
      calls.length = 0;
      changed.mockClear();
      revision(4);
      fail.diff = 1;
      fail.status = 1;
      await expect(client.openProject("p.toma")).rejects.toMatchObject({ code: "io" });
      // No new notice comes, but the change is still pending and the watcher is woken again.
      expect(await client.changedElsewhere("p.toma")).toBe(true);
      changed.mockClear();
      await vi.advanceTimersByTimeAsync(1000);
      expect(changed).toHaveBeenCalledTimes(1);
      await client.openProject("p.toma");
      expect(calls).toEqual(["timeline_diff", "project_status", "project_status"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("adds media from a media notice without a read", async () => {
    const { client, calls, t, changed } = await watched();
    t.emit({ jsonrpc: "2.0", method: "notifications/tomada/media", params: { project: "p.toma", added: [media(N, "b.mp4")], removed: [] } });
    expect(changed).toHaveBeenCalledTimes(1);
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    const project = await client.openProject("p.toma");
    expect(calls).toEqual([]);
    expect(project.media.map((m) => m.name)).toEqual(expect.arrayContaining(["a.mp4", "b.mp4"]));
  });

  it("doesn't take this app's own import for someone else's, whenever its notice comes", async () => {
    const { client, t, changed } = await watched();
    const notice = (m: ReturnType<typeof media>) => t.emit({ jsonrpc: "2.0", method: "notifications/tomada/media", params: { project: "p.toma", added: [m], removed: [] } });
    // Before the import has answered: it can't be told yet, and is looked at again once it has.
    const answer = t.responder!;
    t.responder = (msg) => {
      if (msg.params?.name !== "media_import") return answer(msg);
      notice(media(N, "b.mp4"));
      return toolResult(msg.id!, media(N, "b.mp4"));
    };
    await client.importPaths("p.toma", ["/ws/media/b.mp4"]);
    expect(changed).toHaveBeenCalled();
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    // And after it.
    notice(media(N, "b.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    // The same file from elsewhere, linked at another place, is news. And so is the way back.
    notice(media(N, "moved.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    await client.openProject("p.toma");
    notice(media(N, "b.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(true);
  });

  it("doesn't take the files of a project it brings in as a scene for someone else's, whenever their notice comes", async () => {
    const { client, t, film } = await watched();
    const notice = (m: ReturnType<typeof media>) => t.emit({ jsonrpc: "2.0", method: "notifications/tomada/media", params: { project: "p.toma", added: [m], removed: [] } });
    const answer = t.responder!;
    let brought = false;
    t.responder = (msg) => {
      const said = answer(msg) as ReturnType<typeof toolResult>;
      if (msg.params?.name === "edit_apply") {
        brought = true;
        Object.assign(film, { head: 2, hash: "2" });
        notice(media(N, "part.mp4"));
        return toolResult(msg.id!, { revision: 2, parent: 1, state_hash: "2" });
      }
      if (msg.params?.name !== "project_status" || !brought) return said;
      const status = said.result.structuredContent as EngineStatus;
      return toolResult(msg.id!, { ...status, media: [...status.media, media(N, "part.mp4")] });
    };
    await client.applyEdit("p.toma", { type: "importScenes", at: 60, scenes: [{ id: "one", clipId: "c-one", name: "Part", file: "part.toma", duration: 30, sound: false }] });
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    notice(media(N, "part.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    // What an agent links is news as ever.
    notice(media("c".repeat(64), "theirs.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(true);
  });

  it("knows two places of one file as its own, and none once the project was read with another", async () => {
    const { client, t } = await watched();
    const notice = (m: ReturnType<typeof media>) => t.emit({ jsonrpc: "2.0", method: "notifications/tomada/media", params: { project: "p.toma", added: [m], removed: [] } });
    const answer = t.responder!;
    t.responder = (msg) => {
      if (msg.params?.name !== "media_import") return answer(msg);
      const path = (msg.params.arguments as { path: string }).path;
      return toolResult(msg.id!, { ...media(N, "b.mp4"), path });
    };
    await client.importPaths("p.toma", ["/ws/media/b.mp4", "/ws/media/copy.mp4"]);
    notice(media(N, "b.mp4"));
    notice({ ...media(N, "b.mp4"), path: "media/copy.mp4" });
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    // Read whole, and the file isn't in it any more: the same one from elsewhere is news.
    await (client as unknown as { refresh(id: string, p: unknown): Promise<void>; open: Map<string, unknown> }).refresh("p.toma", (client as unknown as { open: Map<string, unknown> }).open.get("p.toma"));
    notice({ ...media(N, "b.mp4"), path: "media/copy.mp4" });
    expect(await client.changedElsewhere("p.toma")).toBe(true);
  });

  it("hears of an agent's file though an edit of this app's read it meanwhile, and keeps the last place of one that both linked", async () => {
    const O = "c".repeat(64);
    const { client, t } = await watched();
    const notice = (m: ReturnType<typeof media>) => t.emit({ jsonrpc: "2.0", method: "notifications/tomada/media", params: { project: "p.toma", added: [m], removed: [] } });
    // What the project holds in this client's eyes, as after the read that follows an edit.
    (client as unknown as { open: Map<string, { media: Map<string, unknown> }> }).open.get("p.toma")!.media.set(O, media(O, "theirs.mp4"));
    notice(media(O, "theirs.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    expect((await client.openProject("p.toma")).media.map((m) => m.name)).toContain("theirs.mp4");

    const answer = t.responder!;
    t.responder = (msg) => (msg.params?.name === "media_import" ? toolResult(msg.id!, media(N, "b.mp4")) : answer(msg));
    notice(media(N, "a-place.mp4"));
    await client.importPaths("p.toma", ["/ws/media/b.mp4"]);
    notice(media(N, "b.mp4"));
    expect(await client.changedElsewhere("p.toma")).toBe(true);
    const names = (await client.openProject("p.toma")).media.map((m) => m.name);
    expect(names).toContain("b.mp4");
    expect(names).not.toContain("a-place.mp4");
  });

  it("reloads when the tip moved before the watch began", async () => {
    const e = engine();
    e.setWatchRevision(2);
    const client = new EngineClient(e.t, "/ws");
    await client.openProject("p.toma");
    const changed = vi.fn();
    client.watchChanges("p.toma", changed, vi.fn());
    await settle();
    expect(changed).toHaveBeenCalledTimes(1);
    expect(await client.changedElsewhere("p.toma")).toBe(true);
  });

  it("stopped and started at once, stays watched: the first one's unwatch isn't sent after the second's watch", async () => {
    const e = engine();
    const client = new EngineClient(e.t, "/ws");
    await client.openProject("p.toma");
    e.calls.length = 0;
    client.watchChanges("p.toma", vi.fn(), vi.fn())();
    const changed = vi.fn();
    client.watchChanges("p.toma", changed, vi.fn());
    await settle();
    expect(e.calls.at(-1)).toBe("project_watch");
    e.revision(3);
    expect(changed).toHaveBeenCalled();
  });

  it("falls back to polling when the engine ends the watch, and unwatches on stop", async () => {
    const { client, calls, t, ended, stop } = await watched();
    stop();
    await settle();
    expect(calls).toEqual(["project_unwatch"]);

    const again = vi.fn();
    client.watchChanges("p.toma", vi.fn(), again);
    await settle();
    t.emit({ jsonrpc: "2.0", method: "notifications/tomada/watch_ended", params: { project: "p.toma", reason: "moved" } });
    expect(again).toHaveBeenCalledTimes(1);
    expect(ended).not.toHaveBeenCalled();
    calls.length = 0;
    expect(await client.changedElsewhere("p.toma")).toBe(false);
    expect(calls).toEqual(["project_status"]);
  });
});
