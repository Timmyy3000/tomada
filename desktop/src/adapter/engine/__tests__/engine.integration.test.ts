import { add, formatTime, parseTime, toNumber } from "../time";
import { ripplePlan } from "../../../features/timeline/editMath";
import { act, configure, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createElement } from "react";
import { EditorShell } from "../../../app/EditorShell";
import { applyEdit, sequenceDuration, withLinked, type EditOp } from "../../../domain/edits";
import { radiusTarget } from "../../../domain/properties";
import type { LayerAct } from "../../../domain/layerEdits";
import type { Clip, Project, Sequence } from "../../../domain/types";
import { partsOf } from "../../../domain/parts";
import { behindHold, room, sourceAt, sourceSpan, speedProblem, speeds, varies, VARIES } from "../../../domain/speed";
import { shiftOps } from "../../../features/timeline/speedEdits";
import { plainError } from "../errors";
import { captionTrack } from "../../../domain/captions";
import { insertOps } from "../../../features/timeline/editMath";
import { EngineClient, ENGINE_CONTRACT } from "../engineClient";
import { EngineError, McpClient } from "../mcp";
import { joinRoot } from "../paths";
import type { EngineStatus } from "../wire";
import { levelAt } from "../../../domain/mix";
import { timelineCommands } from "../../../features/timeline/commands";
import { createEditorStore, StoreContext } from "../../../state/store";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Runs the real engine. Set TOMADA_MCP to a tomada-mcp binary, for example:
 *   TOMADA_MCP=/path/to/app/target/debug/tomada-mcp bunx vitest run src/adapter/engine
 * ffmpeg must be on PATH to make the test clip.
 */
const BIN = env("TOMADA_MCP");
if (!BIN) console.warn("Engine integration tests skipped: set TOMADA_MCP to the tomada-mcp binary to run them.");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string, o?: { recursive: boolean }): Promise<unknown>;
  writeFile(p: string, data: string): Promise<void>;
  rename(a: string, b: string): Promise<void>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
  access(p: string): Promise<void>;
}

// Engine calls probe media with ffprobe: allow for a loaded machine.
describe.skipIf(!BIN)("engine client against the real engine (TOMADA_MCP)", { timeout: 30_000 }, () => {
  let fs: Fs;
  let root: string;
  const procs: NodeTransport[] = [];
  const exists = (p: string) => fs.access(p).then(() => true, () => false);

  async function start(): Promise<{ client: EngineClient; t: NodeTransport }> {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    let tick = 1_000;
    const client = new EngineClient(t, root, { mediaPresent: exists, now: () => tick++ });
    await client.connect();
    return { client, t };
  }

  let a: EngineClient;
  let project: Project;
  const clip = () => project.media[0]!;
  let made = 0;

  /**
   * Each test starts on its own engine and project: they shared one before, and one slow step on CI failed every test
   * after it. "empty" is a new project, "media" adds clip.mp4, "pair" (the default) puts its linked picture and sound
   * at 0 on V1 and A1.
   */
  async function fresh(level: "empty" | "media" | "pair" = "pair"): Promise<void> {
    ({ client: a } = await start());
    project = await a.createProject({ name: `Cut ${++made}`, folder: root });
    // On screen, as in the app: read again, it isn't opened again.
    a.showing(project.id);
    if (level === "empty") return;
    await a.importPaths(project.id, [`${root}/media/clip.mp4`]);
    project = await a.openProject(project.id);
    if (level === "media") return;
    const plan = insertOps(project.sequence, clip(), 0, 0, clip().duration, "V1");
    if (!plan.ok) throw new Error(plan.reason);
    project = { ...project, sequence: (await a.applyEdit(project.id, plan.op)).sequence };
  }

  // Engines a test started stop with it.
  let mark = 0;
  beforeEach(() => {
    mark = procs.length;
  });
  afterEach(async () => {
    const mine = procs.slice(mark);
    for (const t of mine) t.close();
    await Promise.all(mine.map((t) => t.exited));
  });

  beforeAll(async () => {
    // The engine answers over a real pipe: the same limit here as on CI, not waitFor's 1 s that flaked.
    configure({ asyncUtilTimeout: 10_000 });
    fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-engine-`));
    await fs.mkdir(`${root}/media`);
    await makeClip(`${root}/media/clip.mp4`);
    await fs.writeFile(`${root}/media/bad.mp4`, "not a video");
  }, 60_000);

  afterAll(async () => {
    for (const t of procs) t.close();
    await Promise.all(procs.map((t) => t.exited));
    if (root) await fs.rm(root, { recursive: true, force: true });
  });

  it("connects and reports the contract", async () => {
    ({ client: a } = await start());
    expect(a.serverInfo?.contract).toBe(ENGINE_CONTRACT);
    expect(a.mode).toBe("engine");
  });

  it("creates a project at 1920x1080, 30 fps", async () => {
    ({ client: a } = await start());
    // Home's New project passes the client's default folder; it must land at the root.
    expect(a.defaultFolder).toBe(root);
    project = await a.createProject({ name: "First Cut", folder: a.defaultFolder });
    expect(project.id).toBe("First Cut.toma");
    // The root's own separator: backslashes on Windows.
    expect(project.path).toBe(joinRoot(root, "First Cut.toma"));
    expect(project.sequence).toMatchObject({ fps: 30, frame: { width: 1920, height: 1080 }, clips: [] });
    expect(project.sequence.tracks.map((t) => t.id)).toEqual(["V1", "A1"]);
    expect(await a.historyState(project.id)).toEqual({ canUndo: false, canRedo: false });
    expect((await a.listRecents()).map((r) => r.id)).toEqual(["First Cut.toma"]);
    await expect(a.createProject({ name: "First Cut", folder: root })).rejects.toMatchObject({ code: "unsafe_path", message: expect.stringContaining("already exists") });
  });

  it("imports media inside the root and rejects the rest with reasons", async () => {
    await fresh("empty");
    const r = await a.importPaths(project.id, [
      `${root}/media/clip.mp4`,
      `${root}/media/clip.mp4`, // same bytes again: one asset
      "/somewhere/else/clip.mp4",
      `${root}/media/../../escape.mp4`,
      `${root}/media/absent.mp4`,
      `${root}/media/bad.mp4`,
    ]);
    expect(r.imported).toHaveLength(1);
    expect(r.imported[0]).toMatchObject({ name: "clip.mp4", kind: "video", duration: 60, width: 320, height: 240, hasAudio: true, status: "ready" });
    expect(r.rejected.map((x) => x.name)).toEqual(["clip.mp4", "escape.mp4", "absent.mp4", "bad.mp4"]);
    expect(r.rejected[0]!.reason).toMatch(/outside the project workspace/);
    expect(r.rejected[1]!.reason).toMatch(/outside the project workspace/);
    expect(r.rejected[2]!.reason).toMatch(/does not exist/);
    expect(r.rejected[3]!.reason).toMatch(/reading "bad\.mp4" failed/);
    project = await a.openProject(project.id);
    expect(project.media.map((m) => m.id)).toEqual([r.imported[0]!.id]);
  });

  it("inserts linked picture and sound as one undoable edit", async () => {
    await fresh("media");
    const plan = insertOps(project.sequence, clip(), 0, 0, clip().duration, "V1");
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.clipIds).toHaveLength(2);
    const r = await a.applyEdit(project.id, plan.op);
    const [v, s] = r.sequence.clips;
    const videoId = plan.clipIds[0]!;
    expect(v).toMatchObject({ id: videoId, trackId: "V1", start: 0, sourceIn: 0, duration: 60 });
    expect(s).toMatchObject({ id: `${videoId}-sound`, trackId: "A1", start: 0, duration: 60, linkId: v!.linkId });
    expect(v!.linkId).toBeTruthy();
    expect(r).toMatchObject({ canUndo: true, canRedo: false });
    project = { ...project, sequence: r.sequence };
  });

  it("reads the same timeline back", async () => {
    await fresh();
    const again = await a.openProject(project.id);
    expect(again.sequence).toEqual(project.sequence);
  });

  it("inserts a linked pair onto new rows (V2, A2) as one edit, still linked, and undoes it whole", async () => {
    await fresh();
    // V1 and A1 are busy at 0:00, so placement adds the next rows, as an add at the playhead does.
    const plan = insertOps(project.sequence, clip(), 0, 0, clip().duration);
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.placement.created.map((r) => r.track.ref)).toEqual(["V2", "A2"]);
    const r = await a.applyEdit(project.id, plan.op);
    const videoId = plan.clipIds[0]!;
    const v = r.sequence.clips.find((c) => c.id === videoId);
    const s = r.sequence.clips.find((c) => c.id === `${videoId}-sound`);
    expect(v).toMatchObject({ trackId: "V2", start: 0 });
    expect(s).toMatchObject({ trackId: "A2", start: 0, linkId: v!.linkId });
    const undone = await a.undo(project.id);
    expect(undone!.sequence).toEqual(project.sequence);
  });

  it("moves a linked pair together, and Undo names the move by its label", async () => {
    await fresh();
    const ids = withLinked(project.sequence, [project.sequence.clips[0]!.id]);
    expect(ids).toHaveLength(2);
    const r = await a.applyEdit(project.id, { type: "move", clipIds: ids, delta: 15 }, "Move clip.mp4");
    expect(r.sequence.clips.map((c) => c.start)).toEqual([15, 15]);
    expect(r.undoLabel).toBe("Move clip.mp4");
    expect(await a.historyState(project.id)).toMatchObject({ undoLabel: "Move clip.mp4" });
    project = { ...project, sequence: r.sequence };
  });

  it("names the edit in the Undo tooltip imperatively, while the status stays past tense", async () => {
    await fresh();
    const store = createEditorStore(a);
    await store.getState().openProject(project.id);
    const view = render(createElement(StoreContext.Provider, { value: store }, createElement(EditorShell)));
    try {
      act(() => store.getState().selectClips(withLinked(project.sequence, [project.sequence.clips[0]!.id])));
      act(() => void timelineCommands.delete!());
      // The engine answers over a real pipe, so wait for it.
      await waitFor(() => expect(store.getState().toast?.text).toMatch(/^Deleted clip\.mp4/));
      // The top-bar Undo (the status's own Undo has no tooltip).
      const undo = within(screen.getByRole("banner")).getAllByRole("button", { name: "Undo" }).find((el) => el.hasAttribute("title"))!;
      expect(undo).toHaveAttribute("title", "Undo Delete clip.mp4  Ctrl+Z");
      fireEvent.click(undo);
      await waitFor(() => expect(store.getState().project!.sequence.clips).toHaveLength(2));
    } finally {
      view.unmount();
    }
    project = await a.openProject(project.id);
  });

  it("runs a ripple trim (13E Q) as one batch: the real engine takes it as one undo step", async () => {
    await fresh();
    const before = project.sequence;
    const at = before.clips[0]!.start + 10;
    const plan = ripplePlan(before, "start", at, [], project.media);
    if (!plan.ok) throw new Error(plan.reason);
    const r = await a.applyEdit(project.id, plan.op, "Trim start of clip.mp4");
    for (const c of before.clips) expect(r.sequence.clips.find((x) => x.id === c.id)).toMatchObject({ start: c.start, duration: c.duration - 10, sourceIn: c.sourceIn + 10 });
    await a.undo(project.id);
    const back = (await a.openProject(project.id)).sequence.clips.map(({ id, start, duration, sourceIn }) => ({ id, start, duration, sourceIn }));
    expect(back).toEqual(before.clips.map(({ id, start, duration, sourceIn }) => ({ id, start, duration, sourceIn })));
    project = await a.openProject(project.id);
  });

  it("trims both ends of a pair in one batch, and passes refusals through verbatim", async () => {
    await fresh();
    const ids = project.sequence.clips.map((c) => c.id);
    const r = await a.applyEdit(project.id, { type: "batch", ops: ids.map((id) => ({ type: "trim" as const, clipId: id, edge: "end" as const, delta: -10 })) });
    expect(r.sequence.clips.map((c) => c.duration)).toEqual([50, 50]);
    project = { ...project, sequence: r.sequence };

    const err = await a.applyEdit(project.id, { type: "trim", clipId: ids[0]!, edge: "end", delta: 500 }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(EngineError);
    expect(err).toMatchObject({ code: "invalid_op", message: expect.stringMatching(/ends at 2 s.*Nothing was committed/) });
    expect((await a.openProject(project.id)).sequence).toEqual(project.sequence);
  });

  it("splits a linked pair into two linked pairs", async () => {
    await fresh();
    const ids = project.sequence.clips.map((c) => c.id);
    const r = await a.applyEdit(project.id, { type: "split", clipIds: ids, at: 30 });
    expect(r.sequence.clips).toHaveLength(4);
    const links = new Set(r.sequence.clips.map((c) => c.linkId));
    expect(links.size).toBe(2);
    expect(r.sequence.clips.map((c) => [c.start, c.sourceIn, c.duration]).sort((x, y) => x[0]! - y[0]!)).toEqual([
      [0, 0, 30],
      [0, 0, 30],
      [30, 30, 30],
      [30, 30, 30],
    ]);
  });

  it("undoes the newest edit, whole batch at once, and redoes it", async () => {
    await fresh();
    await a.applyEdit(project.id, { type: "split", clipIds: project.sequence.clips.map((c) => c.id), at: 30 });
    const before = (await a.historyState(project.id)).undoLabel;
    const r = await a.undo(project.id);
    expect(r!.sequence).toEqual(project.sequence);
    expect(r).toMatchObject({ canUndo: true, canRedo: true });
    expect(a.unsupported("redo")).toBeNull();
    const again = await a.redo(project.id);
    expect(again).toMatchObject({ canUndo: true, canRedo: false });
    expect(again!.undoLabel).toBe(before);
    expect(await a.redo(project.id)).toBeNull();
  });

  it("takes a ripple delete with two clips shifting on each track: moves go front first (13E)", async () => {
    await fresh();
    const base = (await a.openProject(project.id)).sequence;
    const first = await a.applyEdit(project.id, { type: "split", clipIds: base.clips.map((c) => c.id), at: 30 });
    const right = first.sequence.clips.filter((c) => c.start === 30).map((c) => c.id);
    const pieces = await a.applyEdit(project.id, { type: "split", clipIds: right, at: 45 });
    // Each track: 0–30, 30–45, 45–60. Ripple delete the first piece: the other two shift 30 frames earlier.
    const head = pieces.sequence.clips.find((c) => c.start === 0)!;
    const plan = ripplePlan(pieces.sequence, "delete", 0, [head.id], project.media);
    if (!plan.ok) throw new Error(plan.reason);
    const r = await a.applyEdit(project.id, plan.op, "Ripple delete clip.mp4");
    expect(r.sequence.clips.map((c) => [c.start, c.duration]).sort((x, y) => x[0]! - y[0]!)).toEqual([
      [0, 15],
      [0, 15],
      [15, 15],
      [15, 15],
    ]);
    for (let i = 0; i < 3; i++) await a.undo(project.id);
    expect((await a.openProject(project.id)).sequence).toEqual(base);
    project = await a.openProject(project.id);
  });

  it("mutes an audio track in the engine and keeps lock and colour for the session", async () => {
    await fresh();
    let r = await a.applyEdit(project.id, { type: "track", trackId: "A1", patch: { muted: true } });
    expect(r.sequence.tracks.find((t) => t.id === "A1")!.muted).toBe(true);
    r = await a.applyEdit(project.id, { type: "track", trackId: "V1", patch: { locked: true, color: "teal" } });
    expect(r.sequence.tracks.find((t) => t.id === "V1")).toMatchObject({ locked: true, color: "teal" });
    await expect(a.applyEdit(project.id, { type: "track", trackId: "V1", patch: { hidden: true, muted: true } })).rejects.toMatchObject({ code: "unsupported" });
    await expect(a.applyEdit(project.id, { type: "props", clipIds: [r.sequence.clips[0]!.id], patch: {} })).rejects.toMatchObject({ code: "unsupported" });
    project = { ...project, sequence: r.sequence };
  });

  it("refuses an edit planned against an old head, without retrying", async () => {
    await fresh();
    const { client: b } = await start();
    const theirs = await b.openProject(project.id);
    await b.applyEdit(project.id, { type: "move", clipIds: withLinked(theirs.sequence, [theirs.sequence.clips[0]!.id]), delta: 3 });

    const err = (await a.applyEdit(project.id, { type: "move", clipIds: [project.sequence.clips[0]!.id], delta: 1 }).catch((e: unknown) => e)) as EngineError;
    expect(err).toBeInstanceOf(EngineError);
    expect(err.code).toBe("stale_revision");
    expect(typeof err.headRevision).toBe("number");

    // What the store does next: reload, then edits plan against the new head.
    project = await a.openProject(project.id);
    expect(project.sequence.clips.map((c) => c.start)).toEqual([3, 3]);
    const r = await a.applyEdit(project.id, { type: "move", clipIds: withLinked(project.sequence, [project.sequence.clips[0]!.id]), delta: -3 });
    expect(r.sequence.clips.map((c) => c.start)).toEqual([0, 0]);
    project = { ...project, sequence: r.sequence };
    b.close();
  });

  it("shows another client's commit pushed by project_watch with no user action, and never reads when nothing changed", async () => {
    await fresh();
    const store = createEditorStore(a);
    await store.getState().openProject(project.id);
    const view = render(createElement(StoreContext.Provider, { value: store }, createElement(EditorShell)));
    const { client: b } = await start();
    try {
      const first = project.sequence.clips[0]!.id;
      act(() => {
        store.getState().selectClips([first]);
        store.getState().seek(12);
      });
      // A quiet project: watched, so nothing is read or reloaded.
      const tools = vi.spyOn((a as unknown as { mcp: McpClient }).mcp, "callTool");
      const reopen = vi.spyOn(a, "openProject");
      await new Promise((r) => setTimeout(r, 1300));
      expect(reopen).not.toHaveBeenCalled();
      expect(tools).not.toHaveBeenCalled();

      // An agent moves the pair 3 frames on its own connection.
      const theirs = await b.openProject(project.id);
      await b.applyEdit(project.id, { type: "move", clipIds: withLinked(theirs.sequence, [first]), delta: 3 }, "Move clip.mp4");
      // Pushed, not polled: well inside the old one-second tick, caught up from timeline_diff with no status read.
      await waitFor(() => expect(store.getState().project!.sequence.clips.map((c) => c.start)).toEqual([3, 3]), { timeout: 500 });
      // The history follows, for Undo; in the app another engine reads that.
      expect(tools.mock.calls.map((c) => c[0]).filter((name) => name !== "history_list")).toEqual(["timeline_diff"]);
      tools.mockRestore();
      expect(store.getState().toast?.text).toBe("Updated from agent");
      // Who made it comes with the notice. This is a second Tomada, a person's: the timeline has no line for it.
      expect(store.getState().landed?.steps).toEqual([{ revision: expect.any(Number), author: "tomada-desktop" }]);
      expect(document.querySelector("[data-agent-line]")).toBeNull();
      // Selection and playhead stay; the agent's edit is the one Undo would take back.
      expect(store.getState().selectedClipIds).toEqual([first]);
      expect(store.getState().frame).toBe(12);
      expect(store.getState().undoLabel).toBe("Move clip.mp4");
      reopen.mockRestore();
    } finally {
      view.unmount();
      b.close();
    }
  });

  it("catches up from timeline_diff to the same project a fresh read gives", async () => {
    await fresh();
    const changed = vi.fn();
    const stop = a.watchChanges(project.id, changed, () => {});
    const { client: b } = await start();
    try {
      await waitFor(async () => expect(await a.changedElsewhere(project.id)).toBe(false));
      // An agent splits the pair and moves the right halves: clips added and changed in one commit, then another.
      let theirs = await b.openProject(project.id);
      const [first] = theirs.sequence.clips;
      const at = first!.start + Math.floor(first!.duration / 2);
      const split = await b.applyEdit(project.id, { type: "split", clipIds: withLinked(theirs.sequence, [first!.id]), at }, "Split");
      theirs = { ...theirs, sequence: split.sequence };
      const right = theirs.sequence.clips.filter((c) => c.start === at).map((c) => c.id);
      await b.applyEdit(project.id, { type: "move", clipIds: right, delta: 6 }, "Move");
      await waitFor(() => expect(changed).toHaveBeenCalled());
      // Wait until the notice for the second commit is in, then catch up once.
      await new Promise((r) => setTimeout(r, 200));
      const caught = await a.openProject(project.id);
      const { client: c } = await start();
      const fresh = await c.openProject(project.id);
      c.close();
      // Clips in the same order; track settings differ only by what this session holds (a lock, a colour).
      expect(caught.sequence.clips).toEqual(fresh.sequence.clips);
      expect(caught.sequence.tracks.map((t) => t.id)).toEqual(fresh.sequence.tracks.map((t) => t.id));
      expect(await a.historyState(project.id)).toEqual(await b.historyState(project.id));
      expect(await a.changedElsewhere(project.id)).toBe(false);
    } finally {
      stop();
      b.close();
    }
    project = await a.openProject(project.id);
  });

  it("says whose steps they were when an agent takes back all of a request in one call", async () => {
    await fresh();
    const changed = vi.fn();
    const stop = a.watchChanges(project.id, changed, () => {});
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const agent = new McpClient(t, { clientName: "an agent" });
    try {
      await agent.initialize();
      await waitFor(async () => expect(await a.changedElsewhere(project.id)).toBe(false));
      const head = async () => (await agent.callTool<{ head_revision: number }>("project_status", { project: project.id })).head_revision;
      const first = (await head()) + 1;
      for (const name of ["One", "Two"]) await agent.callTool("edit_apply", { project: project.id, expected_revision: await head(), ops: [{ op: "set_project_name", name }] });
      await waitFor(() => expect(changed).toHaveBeenCalled());
      await new Promise((r) => setTimeout(r, 200));
      await a.openProject(project.id);
      changed.mockClear();
      const undo = await agent.callTool<{ revision: number }>("edit_undo", { project: project.id, expected_revision: await head(), from: first });
      expect(undo.revision).toBe(first + 3);
      await waitFor(() => expect(changed).toHaveBeenCalled());
      await a.openProject(project.id);
      expect(a.broughtBy(project.id)).toEqual([{ revision: first + 3, author: "an agent" }, { revision: first + 2, author: "an agent" }]);
    } finally {
      stop();
      agent.close();
    }
  });

  it("reopens the same timeline and history after a restart", async () => {
    await fresh();
    await a.applyEdit(project.id, { type: "track", trackId: "A1", patch: { muted: true } });
    project = { ...project, sequence: (await a.applyEdit(project.id, { type: "track", trackId: "V1", patch: { locked: true, color: "teal" } })).sequence };
    const history = await a.historyState(project.id);
    a.close();
    await procs.at(-1)!.exited;
    ({ client: a } = await start());
    const reopened = await a.openProject(project.id);
    expect(reopened.sequence.clips).toEqual(project.sequence.clips);
    expect(await a.historyState(project.id)).toEqual(history);
    // A colour is this session's alone; a lock and a mute are the project's.
    expect(reopened.sequence.tracks.find((x) => x.id === "V1")).toMatchObject({ locked: true, color: null });
    expect(reopened.sequence.tracks.find((x) => x.id === "A1")!.muted).toBe(true);
    project = reopened;
  });

  it("keeps a split's source alignment and links after a restart, and undoes it whole before one", async () => {
    await fresh();
    const [first] = project.sequence.clips;
    const at = first!.start + Math.floor(first!.duration / 2);
    const split = await a.applyEdit(project.id, { type: "split", clipIds: [first!.id], at });
    expect(split.sequence.clips).toHaveLength(4);
    expect((await a.undo(project.id))!.sequence.clips).toEqual(project.sequence.clips);
    expect((await a.redo(project.id))!.sequence.clips).toEqual(split.sequence.clips);
    a.close();
    await procs.at(-1)!.exited;
    ({ client: a } = await start());
    const reopened = await a.openProject(project.id);
    const shape = (p: Project) =>
      p.sequence.clips.map((c) => ({ id: c.id, trackId: c.trackId, start: c.start, sourceIn: c.sourceIn, duration: c.duration, linkId: c.linkId })).sort((x, y) => (x.id < y.id ? -1 : 1));
    expect(shape(reopened)).toEqual(shape({ ...project, sequence: split.sequence }));
    // Each half pairs a picture and its sound with the same times and source.
    const byLink = new Map<string, typeof reopened.sequence.clips>();
    for (const c of reopened.sequence.clips) byLink.set(c.linkId!, [...(byLink.get(c.linkId!) ?? []), c]);
    expect(byLink.size).toBe(2);
    for (const pair of byLink.values()) {
      expect(pair).toHaveLength(2);
      expect(pair[0]).toMatchObject({ start: pair[1]!.start, sourceIn: pair[1]!.sourceIn, duration: pair[1]!.duration });
    }
    const right = reopened.sequence.clips.find((c) => c.start === at)!;
    expect(right.sourceIn).toBe(first!.sourceIn + (at - first!.start));
    // Opened again: what was there then isn't taken back.
    expect(await a.undo(project.id)).toBeNull();
    expect(shape(await a.openProject(project.id))).toEqual(shape(reopened));
  });

  it("opens a clip another client placed (0.14.0 transform and framing) and keeps it through the app's edits", async () => {
    await fresh();
    const pic = project.sequence.clips.find((c) => c.trackId.startsWith("V"))!;
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: project.id });
    await mcp.callTool("edit_apply", {
      project: project.id,
      expected_revision: head_revision,
      batch_id: "integration-placement",
      ops: [{ op: "set_transform", clip: pic.id, x: 100, y: -50, scale: 0.5, rotation: 15, opacity: 0.75, framing: "fit" }],
    });
    mcp.close();
    const placed = { transform: { x: 100, y: -50, scale: 50, rotation: 15, opacity: 75 }, framing: "fit" };
    let p = await a.openProject(project.id);
    expect(p.sequence.clips.find((c) => c.id === pic.id)).toMatchObject(placed);
    // The sound partner has no placement, and the pair is still linked.
    expect(p.sequence.clips.find((c) => c.linkId === pic.linkId && c.id !== pic.id)).not.toHaveProperty("transform");
    const moved = await a.applyEdit(project.id, { type: "move", clipIds: withLinked(p.sequence, [pic.id]), delta: 6 });
    expect(moved.sequence.clips.find((c) => c.id === pic.id)).toMatchObject({ ...placed, start: pic.start + 6 });
    const split = await a.applyEdit(project.id, { type: "split", clipIds: [pic.id], at: pic.start + 6 + Math.floor(pic.duration / 2) });
    const halves = split.sequence.clips.filter((c) => c.trackId === pic.trackId);
    expect(halves).toHaveLength(2);
    for (const h of halves) expect(h).toMatchObject(placed);
    // Undo walks back the app's edits and then the other client's, newest first.
    for (let i = 0; i < 3; i++) await a.undo(project.id);
    p = await a.openProject(project.id);
    expect(p.sequence.clips).toEqual(project.sequence.clips);
  });

  it("opens a clip level another client set (0.16.0 set_clip_gain), plays at it, and keeps it through the app's edits", async () => {
    await fresh();
    const sound = project.sequence.clips.find((c) => c.trackId.startsWith("A"))!;
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: project.id });
    await mcp.callTool("edit_apply", { project: project.id, expected_revision: head_revision, batch_id: "integration-gain", ops: [{ op: "set_clip_gain", clip: sound.id, gain_db: -9 }] });
    // Out of range, or on a picture: refused, and nothing changes.
    for (const op of [
      { op: "set_clip_gain", clip: sound.id, gain_db: 30 },
      { op: "set_clip_gain", clip: project.sequence.clips.find((c) => c.trackId.startsWith("V"))!.id, gain_db: -3 },
    ])
      await expect(mcp.callTool("edit_apply", { project: project.id, expected_revision: head_revision + 1, batch_id: `refused-${op.clip}-${op.gain_db}`, ops: [op] })).rejects.toBeInstanceOf(EngineError);
    mcp.close();
    let p = await a.openProject(project.id);
    const at = (seq: typeof p.sequence, id: string) => seq.clips.find((c) => c.id === id)!;
    expect(at(p.sequence, sound.id).levels?.gainDb).toBe(-9);
    // Heard at -9 dB in the middle of the clip, as the engine renders it (with every track heard).
    const mid = (sound.start + sound.duration / 2) / p.sequence.fps;
    const heard = { ...p.sequence, tracks: p.sequence.tracks.map((tr) => ({ ...tr, muted: false, soloed: false })) };
    expect(20 * Math.log10(levelAt(heard, at(heard, sound.id), mid))).toBeCloseTo(-9, 6);
    const moved = await a.applyEdit(project.id, { type: "move", clipIds: withLinked(p.sequence, [sound.id]), delta: 6 });
    expect(at(moved.sequence, sound.id).levels?.gainDb).toBe(-9);
    const split = await a.applyEdit(project.id, { type: "split", clipIds: [sound.id], at: sound.start + 6 + Math.floor(sound.duration / 2) });
    const halves = split.sequence.clips.filter((c) => c.trackId === sound.trackId);
    expect(halves).toHaveLength(2);
    for (const h of halves) expect(h.levels?.gainDb).toBe(-9);
    // Undo walks back the split, the move and the other client's level, newest first.
    for (let i = 0; i < 3; i++) await a.undo(project.id);
    p = await a.openProject(project.id);
    expect(p.sequence.clips).toEqual(project.sequence.clips);
  });

  it("solo stays the app's: 0.18 refuses to store one, and the app never sends it", async () => {
    await fresh();
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const status = () => mcp.callTool<EngineStatus>("project_status", { project: project.id, detail: "full" });
    const { head_revision } = await status();
    await expect(
      mcp.callTool("edit_apply", { project: project.id, expected_revision: head_revision, batch_id: "integration-solo", ops: [{ op: "set_track", track: 0, solo: true }] }),
    ).rejects.toBeInstanceOf(EngineError);
    const on = await a.applyEdit(project.id, { type: "track", trackId: "A1", patch: { soloed: true } });
    expect(on.sequence.tracks.find((x) => x.id === "A1")!.soloed).toBe(true);
    const after = await status();
    expect(after.head_revision).toBe(head_revision);
    expect(after.state.timeline!.audio_tracks?.some((x) => x.solo) ?? false).toBe(false);
    await a.applyEdit(project.id, { type: "track", trackId: "A1", patch: { soloed: false } });
    mcp.close();
  });

  it("keeps no settings entry for a track put back to all defaults, so its row can go (solo.test's fake does the same)", async () => {
    await fresh();
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const status = () => mcp.callTool<EngineStatus>("project_status", { project: project.id, detail: "full" });
    const { head_revision } = await status();
    const set = (rev: number, muted: boolean) => mcp.callTool("edit_apply", { project: project.id, expected_revision: rev, batch_id: `defaults-${muted}`, ops: [{ op: "set_track", track: 3, muted }] });
    await set(head_revision, true);
    expect((await status()).state.timeline!.audio_tracks?.some((x) => x.track === 3)).toBe(true);
    await set(head_revision + 1, false);
    expect((await status()).state.timeline!.audio_tracks?.some((x) => x.track === 3) ?? false).toBe(false);
    await a.openProject(project.id); // another client moved the head
    await a.undo(project.id);
    await a.undo(project.id);
    mcp.close();
  });

  it("sets a track level and the master level as undoable edits another client sees", async () => {
    await fresh();
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const timeline = async () => (await mcp.callTool<EngineStatus>("project_status", { project: project.id, detail: "full" })).state.timeline!;
    await a.openProject(project.id);
    const track = await a.applyEdit(project.id, { type: "track", trackId: "A1", patch: { gainDb: -6 } });
    expect(track.sequence.tracks.find((x) => x.id === "A1")!.gainDb).toBe(-6);
    const master = await a.applyEdit(project.id, { type: "master", gainDb: -3 });
    expect(master.sequence.masterGainDb).toBe(-3);
    let tl = await timeline();
    expect(tl.audio_tracks?.find((x) => x.track === 0)?.gain_db).toBe(-6);
    expect(tl.master_gain_db).toBe(-3);
    // Reset levels is one step.
    await a.applyEdit(project.id, { type: "batch", ops: [{ type: "track", trackId: "A1", patch: { gainDb: 0 } }, { type: "master", gainDb: 0 }] });
    tl = await timeline();
    expect(tl.audio_tracks?.find((x) => x.track === 0)?.gain_db ?? 0).toBe(0);
    expect(tl.master_gain_db ?? 0).toBe(0);
    await a.undo(project.id);
    tl = await timeline();
    expect([tl.audio_tracks?.find((x) => x.track === 0)?.gain_db, tl.master_gain_db]).toEqual([-6, -3]);
    await a.undo(project.id);
    await a.undo(project.id);
    tl = await timeline();
    expect([tl.audio_tracks?.find((x) => x.track === 0)?.gain_db ?? 0, tl.master_gain_db ?? 0]).toEqual([0, 0]);
    mcp.close();
  });

  it("shows media as missing when its file is gone", async () => {
    await fresh();
    await fs.rename(`${root}/media/clip.mp4`, `${root}/media/moved.mp4`);
    try {
      const p = await a.openProject(project.id);
      expect(p.media[0]).toMatchObject({ status: "missing", statusDetail: expect.stringContaining("media/clip.mp4") });
    } finally {
      await fs.rename(`${root}/media/moved.mp4`, `${root}/media/clip.mp4`);
    }
    expect((await a.openProject(project.id)).media[0]!.status).toBe("ready");
  });

  it("relinks missing media to where its file is now (media_import of the same bytes), and keeps it there", async () => {
    await fresh();
    await fs.mkdir(`${root}/media/found`, { recursive: true });
    await fs.rename(`${root}/media/clip.mp4`, `${root}/media/found/clip.mp4`);
    try {
      const before = await a.openProject(project.id);
      const missing = before.media[0]!;
      expect(missing.status).toBe("missing");
      const history = await a.historyState(project.id);
      // A different file is added as its own media; the missing one stays missing.
      await makeClip(`${root}/media/found/other.mp4`, 3);
      const other = await a.relinkMedia(project.id, missing.id, joinRoot(root, "media/found/other.mp4"));
      expect(other.id).not.toBe(missing.id);
      expect((await a.openProject(project.id)).media.find((m) => m.id === missing.id)!.status).toBe("missing");
      const found = await a.relinkMedia(project.id, missing.id, joinRoot(root, "media/found/clip.mp4"));
      expect(found).toMatchObject({ id: missing.id, status: "ready" });
      // The engine keeps the new place: every clip still uses the same media.
      const p = await a.openProject(project.id);
      expect(p.media[0]).toMatchObject({ id: missing.id, status: "ready" });
      expect(p.sequence.clips.every((c) => c.assetId === missing.id)).toBe(true);
      // A relink is no edit: same clips, same undo and redo.
      expect(p.sequence.clips).toEqual(before.sequence.clips);
      expect(await a.historyState(project.id)).toEqual(history);
    } finally {
      await fs.rename(`${root}/media/found/clip.mp4`, `${root}/media/clip.mp4`);
    }
  });

  it("exports the timeline to an MP4 in exports/ and never replaces an earlier one", async () => {
    await fresh();
    const base = project.id.replace(/\.toma$/, "");
    await fs.mkdir(`${root}/exports`, { recursive: true });
    const r = await a.exportVideo(project.id);
    expect(r).toMatchObject({ fileName: `${base}.mp4`, relativePath: `exports/${base}.mp4`, width: 1920, height: 1080, frames: sequenceDuration(project.sequence) });
    expect(r.seconds).toBeCloseTo(r.frames / 30, 6);
    expect(await exists(r.path)).toBe(true);
    expect(r.path).toBe(joinRoot(root, `exports/${base}.mp4`));
    await expect(a.exportVideo(project.id)).rejects.toBeInstanceOf(EngineError);
  }, 120_000);

  it("refuses unsafe paths, in the client and in the engine", async () => {
    await fresh("empty");
    await expect(a.createProject({ name: "Out", folder: "/tmp" })).rejects.toMatchObject({ code: "unsafe_path" });
    await expect(a.createProject({ name: "Out", folder: "../x" })).rejects.toMatchObject({ code: "unsafe_path" });
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    await expect(mcp.callTool("project_create", { project: "../escape.toma", width: 64, height: 64, frame_rate: 30 })).rejects.toMatchObject({
      code: "unsafe_path",
      message: expect.stringContaining("outside the workspace root"),
    });
    await expect(mcp.callTool("media_import", { project: project.id, path: "/etc/hostname.mp4" })).rejects.toMatchObject({ code: "unsafe_path" });
    mcp.close();
  });

  it("undoes until there is nothing left", async () => {
    await fresh();
    let steps = 0;
    while (await a.undo(project.id)) steps++;
    expect(steps).toBeGreaterThan(0);
    // Every undone edit can still be redone.
    expect(await a.historyState(project.id)).toMatchObject({ canUndo: false, canRedo: true });
    expect((await a.openProject(project.id)).sequence.clips).toEqual([]);
  });

  it("gives a file without a sound stream no sound clip", async () => {
    ({ client: a } = await start());
    await makeClip(`${root}/media/silent.mp4`, 1, false);
    const p = await a.createProject({ name: "Silent", folder: root });
    const r = await a.importPaths(p.id, [`${root}/media/silent.mp4`]);
    expect(r.imported[0]).toMatchObject({ name: "silent.mp4", kind: "video", hasAudio: false });
    const plan = insertOps(p.sequence, r.imported[0]!, 0, 0, r.imported[0]!.duration, "V1");
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.clipIds).toHaveLength(1);
    const applied = await a.applyEdit(p.id, plan.op);
    expect(applied.sequence.clips.map((c) => c.trackId)).toEqual(["V1"]);
  });

  it("fails cleanly with the engine's last output when it dies mid-session", async () => {
    await fresh("empty");
    const { client, t } = await start();
    t.kill();
    const err = (await client.openProject(project.id).catch((e: unknown) => e)) as EngineError;
    expect(err.code).toBe("engine_exited");
    expect(err.message).toContain("[tomada]");
  });
  it("saves an effect, keys and a dissolve, and reads them back as the app holds them (0.31.0)", async () => {
    await fresh();
    const second = insertOps(project.sequence, clip(), 60, 0, 60, "V1");
    if (!second.ok) throw new Error(second.reason);
    const run = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    await run(second.op);
    const [first, next] = project.sequence.clips.filter((c) => c.trackId === "V1").sort((x, y) => x.start - y.start);
    const id = first!.id;
    await run({ type: "addEffect", clipId: id, effect: { id: "fx1", effect: "blur", radius: 6 } });
    await run({ type: "value", clipIds: [id], target: { property: "scale" }, value: 80, frame: 10 });
    // A static opacity under the keys to come, so Reset's set_transform also runs on a keyed property.
    await run({ type: "value", clipIds: [id], target: { property: "opacity" }, value: 60, frame: 10 });
    await run({ type: "keyframe", clipId: id, target: { property: "opacity" }, at: 0, set: { value: 100 } });
    await run({ type: "keyframe", clipId: id, target: { property: "opacity" }, at: 30, set: { value: 50, ease: "smooth" } });
    // Opacity has keys now: the Properties value lands on the key at that frame.
    await run({ type: "value", clipIds: [id], target: { property: "opacity" }, value: 25, frame: 30 });
    await run({ type: "keyframe", clipId: id, target: radiusTarget("fx1"), at: 15, set: { value: 12 } });
    await run({ type: "moveKeyframe", clipId: id, target: radiusTarget("fx1"), from: 15, to: 20 });
    await run({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", from: id, to: next!.id, before: 6, after: 6 } });

    const read = (await a.openProject(project.id)).sequence;
    const c = read.clips.find((x) => x.id === id)!;
    expect(c.transform).toMatchObject({ scale: 80 });
    expect(c.effects).toEqual([{ id: "fx1", effect: "blur", radius: 6 }]);
    expect(c.keyframes).toEqual([
      { property: "opacity", keys: [{ at: 0, value: 100, ease: "linear" }, { at: 30, value: 25, ease: "smooth" }] },
      { property: "effect", effect: "fx1", param: "radius", keys: [{ at: 20, value: 12, ease: "linear" }] },
    ]);
    expect(read.transitions).toEqual([{ id: "tr1", transition: "dissolve", from: id, to: next!.id, before: 6, after: 6 }]);

    // Transform Reset: scale back to 1 and the opacity lane cleared, in one undo step; the blur's lane stays.
    await run({ type: "reset", clipIds: [id], section: "transform" });
    const reset = (await a.openProject(project.id)).sequence.clips.find((x) => x.id === id)!;
    expect(reset.transform).toBeUndefined();
    expect(reset.keyframes?.map((t) => t.property)).toEqual(["effect"]);
    // One undo brings all of it back: a Reset split over two commits would leave the transform or a lane behind.
    await a.undo(project.id);
    const undone = (await a.openProject(project.id)).sequence.clips.find((x) => x.id === id)!;
    expect(undone.transform).toMatchObject({ scale: 80, opacity: 60 });
    expect(undone.keyframes?.map((t) => t.property)).toEqual(["opacity", "effect"]);

    await run({ type: "clearKeyframes", clipId: id, target: { property: "opacity" } });
    await run({ type: "keyframe", clipId: id, target: radiusTarget("fx1"), at: 20, remove: true });
    await run({ type: "removeTransition", id: "tr1" });
    const after = (await a.openProject(project.id)).sequence;
    expect(after.clips.find((x) => x.id === id)!.keyframes).toBeUndefined();
    expect(after.transitions).toBeUndefined();
  });

  it("saves captions and every caption edit, reads them back in frames, and keeps a locked track (0.35.0)", async () => {
    await fresh();
    const run = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const read = async () => (await a.openProject(project.id)).sequence.captions;
    const style = { font: "DM Sans", weight: 600, size: 72, position: "bottom", background: "none", color: "#ffffff", outlineColor: "#000000", outline: 0 } as const;
    await run({
      type: "setCaptions",
      captions: {
        id: "cc",
        style,
        cues: [
          { id: "q1", start: 0, end: 30, text: "Welcome back.", heard: "Welcome back" },
          { id: "q2", start: 45, end: 70, text: "Two\nlines.", style: { position: "top" } },
        ],
      },
    });
    expect(await read()).toEqual({
      id: "cc",
      style,
      cues: [
        // Nobody said when its words are spoken: they share its time by their length.
        { id: "q1", start: 0, end: 30, text: "Welcome back.", heard: "Welcome back", words: [0, 19] },
        { id: "q2", start: 45, end: 70, text: "Two\nlines.", style: { position: "top" }, words: [0, 11] },
      ],
    });

    await run({ type: "cueText", cueId: "q1", text: "Welcome back!" });
    await run({ type: "cueTime", cueId: "q2", start: 40 });
    await run({ type: "captionStyle", patch: { size: 64, background: "box" } });
    await run({ type: "captionStyle", cueId: "q2", patch: null });
    let cc = (await read())!;
    expect(cc.cues.map((c) => [c.id, c.start, c.end, c.text, c.style])).toEqual([
      ["q1", 0, 30, "Welcome back!", undefined],
      ["q2", 40, 70, "Two\nlines.", undefined],
    ]);
    expect(cc.style).toEqual({ ...style, size: 64, background: "box" });

    // Locked: cue edits are refused, the lock and the eye still work.
    await run({ type: "captionTrack", patch: { locked: true, hidden: true } });
    await expect(a.applyEdit(project.id, { type: "removeCue", cueId: "q1" })).rejects.toMatchObject({ code: "invalid_op" });
    await run({ type: "captionTrack", patch: { locked: false } });
    await run({ type: "removeCue", cueId: "q1" });
    cc = (await read())!;
    expect(cc.hidden).toBe(true);
    expect(cc.cues.map((c) => c.id)).toEqual(["q2"]);

    // Only the bundled font can be drawn until fonts can be imported; the edit is refused before the engine.
    await expect(a.applyEdit(project.id, { type: "captionStyle", patch: { font: "Manrope" } })).rejects.toMatchObject({ code: "unsupported" });
    // Removing the cue is one undo step.
    await a.undo(project.id);
    expect((await read())!.cues.map((c) => c.id)).toEqual(["q1", "q2"]);
    await run({ type: "setCaptions", captions: null });
    expect(await read()).toBeUndefined();
  });

  it("keeps which clips belong together, separates them and links them again (0.50.0)", async () => {
    await fresh();
    if (a.unsupported("link")) return; // the pinned engine is older
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const of = (stream: "V" | "A") => project.sequence.clips.filter((c) => c.trackId.startsWith(stream)).sort((x, y) => x.start - y.start);
    const starts = () => [of("V").map((c) => c.start), of("A").map((c) => c.start)];
    const [v, s] = [of("V")[0]!, of("A")[0]!];
    const together = () => of("V").every((c, i) => c.linkId !== undefined && c.linkId === of("A")[i]?.linkId);
    expect(v.linkId).toMatch(/^linked-/);
    expect(together()).toBe(true);
    // Both named: each does what is said, once.
    await apply({ type: "move", clipIds: [v.id, s.id], delta: 30 });
    expect(starts()).toEqual([[30], [30]]);
    // One named: it alone, and they stay a pair at their distance.
    await apply({ type: "move", clipIds: [s.id], delta: 4 });
    expect(starts()).toEqual([[30], [34]]);
    expect(together()).toBe(true);
    await apply({ type: "move", clipIds: [v.id, s.id], delta: -10 });
    expect(starts()).toEqual([[20], [24]]);
    await apply({ type: "trim", clipId: v.id, edge: "end", delta: -2 });
    expect(of("V")[0]!.duration).toBe(v.duration - 2);
    expect(of("A")[0]!.duration).toBe(s.duration);
    // Separated, and nothing moves; also by their names they are no pair any more.
    await apply({ type: "link", clipIds: [v.id, s.id], linked: false });
    expect([of("V")[0]!.linkId, of("A")[0]!.linkId]).toEqual([undefined, undefined]);
    expect(starts()).toEqual([[20], [24]]);
    const { client: b } = await start();
    expect((await b.openProject(project.id)).sequence.clips.every((c) => c.linkId === undefined)).toBe(true);
    b.close();
    await apply({ type: "link", clipIds: [v.id, s.id], linked: true });
    expect(together()).toBe(true);
    expect(starts()).toEqual([[20], [24]]);
    // Split together: two pairs.
    await apply({ type: "split", clipIds: [v.id], at: 34 });
    expect(starts()).toEqual([[20, 34], [24, 34]]);
    expect(together()).toBe(true);
    expect(new Set(of("V").map((c) => c.linkId)).size).toBe(2);
    await a.undo(project.id);
    await a.undo(project.id);
    project = await a.openProject(project.id);
    expect(project.sequence.clips.every((c) => c.linkId === undefined)).toBe(true);
  });

  it("changes one of a pair on purpose, and believes the state over the names (0.50.0)", async () => {
    await fresh();
    if (a.unsupported("link")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const [v, s] = ["V", "A"].map((stream) => project.sequence.clips.find((c) => c.trackId.startsWith(stream))!) as [Clip, Clip];
    const now = (id: string) => project.sequence.clips.find((c) => c.id === id);
    // An edge dragged with Alt.
    await apply({ type: "batch", ops: [{ type: "trim", clipId: s.id, edge: "end", delta: -5 }] });
    expect([now(v.id)!.duration, now(s.id)!.duration]).toEqual([v.duration, s.duration - 5]);
    expect(now(v.id)!.linkId).toBe(now(s.id)!.linkId);
    // To another track by itself, which then goes: the sound stays.
    const row = { ...project.sequence.tracks.find((t) => t.id === "V1")!, id: "t-new", ref: "V2" };
    await apply({ type: "batch", ops: [{ type: "insert", id: "low", clip: { trackId: "V1", assetId: clip().id, start: 200, sourceIn: 0, duration: 10 } }, { type: "addTrack", track: row, index: 0 }, { type: "move", clipIds: [v.id, s.id], delta: 0, tracks: { [v.id]: "t-new" } }] });
    expect([now(v.id)!.trackId, now(s.id)!.trackId, now(s.id)!.start]).toEqual(["V2", "A1", 0]);
    await apply({ type: "removeTrack", trackId: "V2" });
    expect([now(v.id), now(s.id)?.linkId, !!now(s.id)]).toEqual([undefined, undefined, true]);
    await a.undo(project.id);
    project = await a.openProject(project.id);
    expect(now(v.id)!.linkId).toBe(now(s.id)!.linkId);
    // Alt+click and Delete.
    await apply({ type: "delete", clipIds: [s.id] });
    expect([!!now(v.id), !!now(s.id)]).toEqual([true, false]);
    await a.undo(project.id);
    // Separated by an agent: X and X-sound by their names, and no pair.
    expect(s.id).toBe(`${v.id}-sound`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: project.id });
    await mcp.callTool("edit_apply", { project: project.id, expected_revision: head_revision, ops: [{ op: "link_clips", clips: [v.id, s.id], linked: false }] });
    project = await a.openProject(project.id);
    expect([now(v.id)!.linkId, now(s.id)!.linkId]).toEqual([undefined, undefined]);
    await apply({ type: "move", clipIds: [v.id], delta: 7 });
    expect([now(v.id)!.start, now(s.id)!.start]).toEqual([7, 0]);
  });

  it("plays a clip faster, backwards and as filmed again, and holds a frame of it (0.51.0)", async () => {
    await fresh();
    if (a.unsupported("speed")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const on = (stream: "V" | "A") => project.sequence.clips.filter((c) => c.trackId.startsWith(stream)).sort((x, y) => x.start - y.start);
    const facts = () => [...on("V"), ...on("A")].map((c) => [c.start, c.duration, c.sourceIn, c.speed]);
    const v = on("V")[0]!;
    await apply({ type: "split", clipIds: [v.id], at: 20 });
    const was = facts();
    const speed = (duration: number, backwards = false, push = true): EditOp => ({ type: "speed", clipId: v.id, duration, backwards, push });
    await apply(speed(10));
    expect([on("V")[0], on("A")[0]].map((c) => [c!.duration, c!.speed])).toEqual([[10, 2], [10, 2]]);
    expect([on("V")[1]!.start, on("A")[1]!.start]).toEqual([10, 10]);
    await expect(a.applyEdit(project.id, speed(30, false, false))).rejects.toMatchObject({ code: "invalid_op" });
    await apply(speed(20, true));
    expect(on("V")[0]).toMatchObject({ speed: -1, duration: 20, sourceIn: 20 });
    // It is trimmed and cut by its own clock.
    await apply({ type: "batch", ops: [v.id, on("A")[0]!.id].map((clipId) => ({ type: "trim", clipId, edge: "start", delta: 4 }) as const) });
    expect(on("V")[0]).toMatchObject({ start: 4, sourceIn: 16, duration: 16 });
    await a.undo(project.id);
    await apply(speed(20));
    expect(facts()).toEqual(was);
    await apply({ type: "hold", clipId: v.id, at: 8, duration: 15 });
    expect(on("V").map((c) => [c.start, c.duration, c.sourceIn, c.speed])).toEqual([[0, 8, 0, undefined], [8, 15, 8, 0], [23, 12, 8, undefined], [35, ...was[1]!.slice(1)]]);
    expect(on("A").map((c) => c.start)).toEqual([0, 23, 35]);
    expect(on("V")[2]!.linkId).toBe(on("A")[1]!.linkId);
  });

  it("shows a clip that changes its speed at the places the engine has, whole and cut (0.61.0)", async () => {
    await fresh();
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const v = project.sequence.clips.find((c) => c.trackId.startsWith("V"))!;
    const status = () => mcp.callTool<EngineStatus>("project_status", { project: project.id, detail: "full" });
    await mcp.callTool("edit_apply", {
      project: project.id,
      expected_revision: (await status()).head_revision,
      batch_id: "integration-ramps",
      ops: [{ op: "set_speed", clip: v.id, speed: "1/4", at: "1/2", duration: "1/2", pitch: "follow" }, { op: "set_speed", clip: v.id, speed: 1, at: "3/2", duration: "1/2", pitch: "follow" }],
    });
    project = await a.openProject(project.id);
    const pair = () => project.sequence.clips.filter((c) => c.linkId === v.linkId);
    expect(pair()).toHaveLength(2);
    const whole = pair().find((c) => c.id === v.id)!;
    for (const c of pair()) expect([c.ramps?.length, speeds(c)]).toEqual([2, [0.25, 1]]);
    // As much of the file as before, in a longer time: 82.5 frames of the film, which the app shows as 83.
    expect(sourceSpan(whole)[1]).toBeGreaterThan(v.duration - 1);
    expect(sourceSpan(whole)[1]).toBeLessThanOrEqual(v.duration + 0.5);
    expect(whole.duration).toBeGreaterThan(v.duration);
    // Cut at any frame the engine says where the second part begins in the file: that is where the app has it.
    for (const at of [8, 15, 19, 24, 29, 37, 45, 48, 55, 62]) {
      const said = applyEdit(project.sequence, { type: "split", clipIds: pair().map((c) => c.id), at }, () => 60);
      await a.applyEdit(project.id, { type: "split", clipIds: pair().map((c) => c.id), at });
      const cut = (await status()).state.timeline!.clips.filter((c) => Math.round(toNumber(parseTime(c.start)) * 30) === at);
      expect(cut).toHaveLength(2);
      for (const c of cut) expect(Math.abs(toNumber(parseTime(c.source_in)) * 30 - sourceAt(whole, at)), `at frame ${at}`).toBeLessThan(1e-6);
      const now = (await a.openProject(project.id)).sequence;
      const places = (s: Sequence) => s.clips.map((c) => [c.trackId, c.start, c.duration, ...[0, c.duration / 2, c.duration].map((into) => sourceAt(c, into).toFixed(5))].join(" ")).sort();
      expect(places(now)).toEqual(places(said));
      await a.undo(project.id);
    }
    // One speed for all of it is the chat's to give: said here, and nothing is changed.
    await expect(a.applyEdit(project.id, { type: "speed", clipId: v.id, duration: 30, backwards: false, push: true })).rejects.toMatchObject({ message: VARIES });
    // Trimmed out to the file's end and in again, the engine takes what the app says there is room for.
    const free = room(whole, clip().duration);
    await a.applyEdit(project.id, { type: "batch", ops: pair().map((c) => ({ type: "trim", clipId: c.id, edge: "start", delta: 20 }) as const) });
    project = await a.openProject(project.id);
    const late = pair().find((c) => c.id === v.id)!;
    expect(room(late, clip().duration)).toEqual({ start: free.start + 20, end: free.end });
    await a.applyEdit(project.id, { type: "batch", ops: pair().map((c) => ({ type: "trim", clipId: c.id, edge: "start", delta: -20 }) as const) });
    project = await a.openProject(project.id);
    expect(sourceSpan(pair().find((c) => c.id === v.id)!)[0]).toBeCloseTo(0, 6);
    // A part that goes evenly takes a speed by hand.
    await a.applyEdit(project.id, { type: "split", clipIds: pair().map((c) => c.id), at: 32 });
    project = await a.openProject(project.id);
    const behind = project.sequence.clips.filter((c) => c.start === 32).map((c) => c.id);
    await a.applyEdit(project.id, { type: "split", clipIds: behind, at: 42 });
    project = await a.openProject(project.id);
    const slow = project.sequence.clips.find((c) => c.start === 32 && c.trackId.startsWith("V"))!;
    expect([varies(slow), speeds(slow)]).toEqual([false, [0.25, 0.25]]);
    const made = await a.applyEdit(project.id, { type: "speed", clipId: slow.id, duration: 5, backwards: false, push: true });
    const faster = made.sequence.clips.find((c) => c.id === slow.id)!;
    expect([faster.duration, faster.speed, faster.ramps]).toEqual([5, 0.5, undefined]);
    expect(faster.sourceIn).toBeCloseTo(sourceAt(slow, 0), 5);
    mcp.close();
  });

  it("changes and removes a key that another speed put between two frames (0.51.0)", async () => {
    await fresh();
    if (a.unsupported("speed")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const id = project.sequence.clips.find((c) => c.trackId === "V1")!.id;
    const keys = () => project.sequence.clips.find((c) => c.id === id)!.keyframes?.[0]?.keys.map((k) => [k.at, k.value]) ?? [];
    const target = { property: "opacity" } as const;
    for (const [at, value] of [[0, 100], [15, 50]] as const) await apply({ type: "keyframe", clipId: id, target, at, set: { value } });
    const { duration } = project.sequence.clips.find((c) => c.id === id)!;
    await apply({ type: "speed", clipId: id, duration: Math.round(duration / 2), backwards: false, push: true });
    expect(keys()).toEqual([[0, 100], [8, 50]]);
    await apply({ type: "keyframe", clipId: id, target, at: 8, set: { value: 30 } });
    expect(keys()).toEqual([[0, 100], [8, 30]]);
    await apply({ type: "keyframe", clipId: id, target, at: 8, remove: true });
    expect(keys()).toEqual([[0, 100]]);
  });

  it("lets a key hold the value before it, and be another again (0.56.0)", async () => {
    await fresh();
    if (a.unsupported("heldKeys")) return; // the pinned engine is older
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const id = project.sequence.clips.find((c) => c.trackId === "V1")!.id;
    const keys = () => project.sequence.clips.find((c) => c.id === id)!.keyframes?.[0]?.keys.map((k) => [k.at, k.value, k.ease]) ?? [];
    const target = { property: "opacity" } as const;
    await apply({ type: "keyframe", clipId: id, target, at: 0, set: { value: 100 } });
    await apply({ type: "keyframe", clipId: id, target, at: 15, set: { value: 50 } });
    // As the key's choices do it.
    await apply({ type: "keyframe", clipId: id, target, at: 15, set: { value: 50, ease: "hold" } });
    expect(keys()).toEqual([[0, 100, "linear"], [15, 50, "hold"]]);
    await apply({ type: "keyframe", clipId: id, target, at: 15, set: { value: 50, ease: "smooth" } });
    expect(keys()).toEqual([[0, 100, "linear"], [15, 50, "smooth"]]);
  });

  it("knows what goes along when a clip before a group, or in one, lasts longer or holds a frame (0.55.0)", async () => {
    await fresh();
    if (a.unsupported("group")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const mcp = new McpClient(await spawnEngine(BIN!, root).then((t) => (procs.push(t), t)));
    await mcp.initialize();
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: project.id });
    const text = (id: string, start: string) => ({ op: "add_text", id, text: id, font: "DM Sans 700", size_px: 60, x: 900, y: 500, start, duration: "1/2" });
    const sound = (id: string, track: number, start: string) => ({ op: "add_clip", id, media: clip().id, stream: "audio", track, start, source_in: "0", duration: "1" });
    await mcp.callTool("edit_apply", { project: project.id, expected_revision: head_revision, ops: [sound("music", 1, "7/6"), sound("free", 1, "4"), text("title", "3/2"), text("own", "5/6"), text("logo", "1")] });
    project = await a.openProject(project.id);
    const [v] = project.sequence.clips.filter((c) => c.trackId === "V1");
    for (const at of [20, 40]) await apply({ type: "split", clipIds: [project.sequence.clips.filter((c) => c.trackId === "V1").sort((x, y) => y.start - x.start)[0]!.id], at });
    await apply({ type: "setCaptions", captions: captionTrack([[5, 9], [22, 30], [42, 50], [85, 95], [125, 135], [140, 150]].map(([start, end], i) => ({ id: `q${i}`, start: start!, end: end!, text: `${i}` }))) });
    const from = (start: number) => project.sequence.clips.filter((c) => c.start === start && !["music", "free"].includes(c.id)).map((c) => c.id);
    await apply({ type: "group", path: "fight", clipIds: [...from(40), "music"], cueIds: ["q2"], layerIds: ["title"] });
    // A further one, with a caption, on a track nothing makes room on.
    await apply({ type: "group", path: "outro", clipIds: ["free"], cueIds: ["q4"] });

    /** Where everything is: the halves of a cut clip have names of the engine's own. */
    const places = (s: Sequence) => ({
      clips: s.clips.map((c) => `${c.trackId} ${c.start}+${c.duration}${c.speed === undefined ? "" : ` at ${c.speed}`}`).sort(),
      beside: Object.fromEntries([...s.captions!.cues, ...s.layers!].map((o) => [o.id, [o.start, o.end]])),
    });
    /** What the app says will be is what the engine makes of it; and undone, it is as it was. */
    const same = async (...ops: EditOp[]) => {
      const before = project;
      for (const op of ops) {
        const said = places(applyEdit(project.sequence, op, () => 60));
        await apply(op);
        expect(places(project.sequence)).toEqual(said);
      }
      const after = places(project.sequence);
      for (const _ of ops) await a.undo(project.id);
      project = await a.openProject(project.id);
      expect(places(project.sequence)).toEqual(places(before.sequence));
      return after;
    };
    const slower = (clipId: string, duration = 40): EditOp => ({ type: "speed", clipId, duration, backwards: false, push: true });
    // Before the group, in none: all of the group goes along, with its caption every later one, and with those the
    // group one of them is in. What is beside it stays.
    const second = project.sequence.clips.find((c) => c.trackId === "V1" && c.start === 20)!.id;
    expect((await same(slower(second))).beside).toMatchObject({ q1: [22, 30], q2: [62, 70], q3: [105, 115], q4: [145, 155], q5: [160, 170], title: [65, 80], own: [25, 40], logo: [30, 45] });
    expect((await same(slower(second))).clips).toContain("A2 140+30");
    await same(slower(second, 10));
    await same({ type: "hold", clipId: second, at: 30, duration: 15 });
    // Closing up, a caption that stays is in the way: the app says so before it asks, and the engine refuses it.
    await apply({ type: "cueTime", cueId: "q1", start: 31, end: 41 });
    expect(speedProblem(project.sequence, slower(second, 10) as Extract<EditOp, { type: "speed" }>)).toMatch(/^The caption “1” stays, and a later one would land on it/);
    expect(await a.applyEdit(project.id, slower(second, 10)).then(() => "", (e: unknown) => plainError(e).text)).toBe("A caption would land on another one. Move or shorten one of them first.");
    await a.undo(project.id);
    project = await a.openProject(project.id);
    // In a group itself: of that goes what begins later, and all later captions.
    await apply({ type: "group", path: "talk", clipIds: [...from(0), ...from(20)], cueIds: ["q0", "q1"], layerIds: ["own"] });
    expect((await same(slower(v!.id))).beside).toMatchObject({ q0: [5, 9], q1: [42, 50], q2: [62, 70], q3: [105, 115], own: [45, 60], title: [65, 80], logo: [30, 45] });
    await same(slower(v!.id, 10));
    // And a held frame that is made longer, or shorter, as the app sends it.
    await apply({ type: "hold", clipId: v!.id, at: 10, duration: 15 });
    const hold = project.sequence.clips.find((c) => c.speed === 0)!;
    // Captions from speech touch between two frames: q3, in no group, ends where the group's q4 begins.
    const now = await mcp.callTool<{ head_revision: number; state: { timeline: { captions: { cues: { id: string; start: string }[] } } } }>("project_status", { project: project.id, detail: "full" });
    const meet = formatTime(add(parseTime(now.state.timeline.captions.cues.find((q) => q.id === "q4")!.start), parseTime("1/100")));
    await mcp.callTool("edit_apply", { project: project.id, expected_revision: now.head_revision, ops: [{ op: "update_cue", id: "q4", start: meet }, { op: "update_cue", id: "q3", end: meet }] });
    project = await a.openProject(project.id);
    for (const by of [12, -6]) {
      const trim: EditOp = { type: "trim", clipId: hold.id, edge: "end", delta: by };
      const move = shiftOps(behindHold(project.sequence, hold), by, sequenceDuration(project.sequence));
      await same({ type: "batch", ops: by > 0 ? [...move, trim] : [trim, ...move] });
    }
  });

  it("makes a part of the film, moves, names, hides and locks it, and takes it apart (0.52.0)", async () => {
    await fresh();
    if (a.unsupported("group")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const parts = () => partsOf(project.sequence);
    const v = project.sequence.clips.find((c) => c.trackId === "V1")!;
    await apply({ type: "split", clipIds: [v.id], at: 20 });
    const later = project.sequence.clips.filter((c) => c.start === 20).map((c) => c.id);
    await apply({ type: "group", path: "Boss fight", clipIds: later });
    expect(parts().map((p) => [p.path, p.start, p.clips.length, p.count])).toEqual([["Boss fight", 20, 2, 1]]);
    await apply({ type: "moveGroup", path: "Boss fight", delta: 30 });
    expect(parts()[0]!.clips.map((c) => c.start)).toEqual([50, 50]);
    // Something is in the way: refused, in plain words.
    const refused = (op: EditOp) => a.applyEdit(project.id, op).then(() => "done", (e: unknown) => plainError(e).text);
    expect(await refused({ type: "moveGroup", path: "Boss fight", delta: -40 })).toMatch(/in the way/);
    await apply({ type: "renameGroup", path: "Boss fight", to: "Finale" });
    await apply({ type: "groupState", path: "Finale", patch: { hidden: true } });
    await apply({ type: "groupState", path: "Finale", patch: { locked: true } });
    expect(parts()).toMatchObject([{ path: "Finale", hidden: true, locked: true }]);
    expect(await refused({ type: "moveGroup", path: "Finale", delta: 3 })).toMatch(/The group “Finale” is locked/);
    await apply({ type: "groupState", path: "Finale", patch: { locked: false } });
    // Hidden it is named, and taken apart it shows again.
    await apply({ type: "renameGroup", path: "Finale", to: "The end" });
    expect(parts()).toMatchObject([{ path: "The end", hidden: true, locked: false }]);
    await apply({ type: "renameGroup", path: "The end", to: null });
    expect(parts()).toEqual([]);
    expect(project.sequence.clips.filter((c) => later.includes(c.id)).map((c) => c.start)).toEqual([50, 50]);
    // Captions sent again stay where they are.
    await apply({ type: "setCaptions", captions: captionTrack([{ id: "q1", start: 0, end: 10, text: "One" }]) });
    await apply({ type: "group", path: "Boss fight", clipIds: later, cueIds: ["q1"] });
    const { captions } = project.sequence;
    await apply({ type: "setCaptions", captions: { ...captions!, cues: captions!.cues.map((c) => ({ ...c, text: "Two" })) } });
    expect(project.sequence.captions!.cues[0]).toMatchObject({ text: "Two", group: "Boss fight" });
    await apply({ type: "removeGroup", path: "Boss fight" });
    expect(project.sequence.clips.some((c) => later.includes(c.id))).toBe(false);
  });

  it("keeps the halves of a separated pair apart, and splits past a partner on a locked track (0.50.0)", async () => {
    await fresh();
    if (a.unsupported("link")) return;
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const on = (stream: "V" | "A") => project.sequence.clips.filter((c) => c.trackId.startsWith(stream)).sort((x, y) => x.start - y.start);
    const [v, s] = [on("V")[0]!, on("A")[0]!];
    await apply({ type: "track", trackId: "A1", patch: { locked: true } });
    await apply({ type: "split", clipIds: [v.id], at: 12 });
    expect([on("V").length, on("A").length]).toEqual([2, 1]);
    await a.undo(project.id);
    await apply({ type: "track", trackId: "A1", patch: { locked: false } });
    await apply({ type: "link", clipIds: [v.id, s.id], linked: false });
    // Both at once, so that their second halves are X-12 and X-12-sound, at one place.
    await apply({ type: "split", clipIds: [v.id, s.id], at: 12 });
    expect([...on("V"), ...on("A")].map((c) => c.linkId)).toEqual([undefined, undefined, undefined, undefined]);
    await apply({ type: "delete", clipIds: [on("A")[1]!.id] });
    expect([on("V").length, on("A").length]).toEqual([2, 1]);
  });

  it("puts a pair an older agent made down as one with its first edit, and deletes one of two (0.50.0)", async () => {
    await fresh();
    if (a.unsupported("link")) return;
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const status = () => mcp.callTool<{ head_revision: number; state: { timeline: { clips: { id: string; link?: string }[] } } }>("project_status", { project: project.id, detail: "full" });
    const add = { op: "add_clip", media: clip().id, start: "20", source_in: "0", duration: "1/2" };
    await mcp.callTool("edit_apply", { project: project.id, expected_revision: (await status()).head_revision, ops: [{ ...add, id: "vA", stream: "video", track: 0 }, { ...add, id: "aA", stream: "audio", track: 0 }] });
    project = await a.openProject(project.id);
    expect(project.sequence.clips.find((c) => c.id === "aA")!.linkId).toBe("link-vA");
    // Moved apart they would no longer be found by their place: so they are put down as a pair.
    project = { ...project, sequence: (await a.applyEdit(project.id, { type: "move", clipIds: ["aA"], delta: 6 })).sequence };
    const pair = project.sequence.clips.filter((c) => c.id === "vA" || c.id === "aA");
    expect(pair.map((c) => c.linkId)).toEqual([pair[0]!.linkId, pair[0]!.linkId]);
    expect(pair[0]!.linkId).toMatch(/^linked-/);
    const { sequence } = await a.applyEdit(project.id, { type: "delete", clipIds: ["aA"] });
    expect(sequence.clips.map((c) => c.id)).toContain("vA");
    expect(sequence.clips.find((c) => c.id === "vA")!.linkId).toBeUndefined();
  });

  it("gives captions a colour and an outline, all or one, and takes them away again (0.50.0)", async () => {
    await fresh();
    if (a.unsupported("captionLook")) return; // the pinned engine is older
    const apply = async (op: EditOp) => (project = { ...project, sequence: (await a.applyEdit(project.id, op)).sequence });
    const track = () => project.sequence.captions!;
    const cues = [{ id: "q1", start: 0, end: 15, text: "One" }, { id: "q2", start: 15, end: 30, text: "Two" }];
    await apply({ type: "setCaptions", captions: captionTrack(cues) });
    await apply({ type: "captionStyle", patch: { color: "#ffd400" } });
    await apply({ type: "captionStyle", patch: { outlineColor: "#cc0000", outline: 6 } });
    await apply({ type: "captionStyle", cueId: "q2", patch: { outline: 0 } });
    expect(track().style).toMatchObject({ color: "#ffd400", outlineColor: "#cc0000", outline: 6 });
    expect(track().cues.map((c) => c.style)).toEqual([undefined, { outline: 0 }]);
    await apply({ type: "captionStyle", cueId: "q2", patch: null });
    expect(track().cues[1]!.style).toBeUndefined();
    await apply({ type: "captionStyle", patch: { outline: 0 } });
    await apply({ type: "captionStyle", patch: { color: "#ffffff" } });
    expect(track().style).toMatchObject({ color: "#ffffff", outline: 0 });
    await a.undo(project.id);
    project = await a.openProject(project.id);
    expect(track().style.color).toBe("#ffd400");
  });

  it("keeps a text's number and its words' times through every edit by hand (0.49.0)", async () => {
    await fresh();
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    const status = () => mcp.callTool<{ head_revision: number; state: { layers: Record<string, unknown>[] } }>("project_status", { project: project.id, detail: "full" });
    const font = await mcp.callTool<{ hash: string }>("asset_import", { project: project.id, path: "DM Sans", kind: "font" });
    const text = { op: "add_text", font: font.hash, size_px: 90, x: 960, y: 600, align: "center", color: "#ffffff", start: "1", duration: "2" };
    await mcp.callTool("edit_apply", {
      project: project.id,
      expected_revision: (await status()).head_revision,
      ops: [
        { ...text, id: "count", text: "{number} %", number: { decimals: 1 } },
        { op: "set_keyframes", layer: "count", property: "number", keys: [{ at: "0", value: 0 }, { at: "1", value: 100, ease: "ease_out" }] },
        { ...text, id: "line", text: "one two three", word_times: ["0", "1/2", "1"], y: 800 },
      ],
    });
    project = await a.openProject(project.id);
    expect(project.sequence.layers!.map((l) => [l.id, l.words, l.start, l.end])).toEqual([["count", "100.0 %", 30, 90], ["line", "one two three", 30, 90]]);
    const raw = async (id: string) => (await status()).state.layers.find((l) => l.id === id)!;
    const lane = async () => ((await raw("count")).keyframes as { property: string; keys: { at: unknown; value: number }[] }[]).find((l) => l.property === "number")!.keys.map((k) => [String(k.at), k.value]);
    const act = async (id: string, act: LayerAct) => (project = { ...project, sequence: (await a.applyEdit(project.id, { type: "layers", ids: [id], act })).sequence });
    for (const id of ["count", "line"]) {
      await act(id, { do: "words", words: id === "count" ? "up {number} % now" : "one new three four" });
      await act(id, { do: "size", size: 64 });
      await act(id, { do: "color", color: "#ff8800" });
      await act(id, { do: "shift", by: 15 });
    }
    expect(await raw("count")).toMatchObject({ text: "up {number} % now", size_px: 64, number: { decimals: 1 }, start: "3/2" });
    expect(await lane()).toEqual([["0", 0], ["1", 100]]);
    expect(await raw("line")).toMatchObject({ text: "one new three four", size_px: 64, word_times: ["0", "1/2", "1"], start: "3/2" });
    // Trimmed at its start, what it does begins with it, as with any other animation.
    await act("count", { do: "trim", edge: "start", by: 6 });
    expect(await raw("count")).toMatchObject({ number: { decimals: 1 }, start: "17/10" });
    expect(await lane()).toEqual([["0", 0], ["1", 100]]);
    // Every part of the number by itself, and the rest of it as it was.
    const count = () => project.sequence.layers!.find((l) => l.id === "count")!;
    await act("count", { do: "count", set: { before: "$", after: "" } });
    await act("count", { do: "count", set: { to: 12500.5 } });
    await act("count", { do: "count", set: { from: 500 } });
    await act("count", { do: "count", set: { takes: 36 } });
    await act("count", { do: "count", set: { decimals: 2, separator: "point" } });
    expect(count().words).toBe("$12.500,50");
    expect(count().count).toEqual({ before: "$", after: "", from: 500, to: 12500.5, takes: 36, decimals: 2, separator: "point" });
    expect(await raw("count")).toMatchObject({ text: "${number}", number: { decimals: 2, separator: "." } });
    await act("count", { do: "count", set: { separator: "none" } });
    expect((await raw("count")).number).not.toHaveProperty("separator");
    expect(await lane()).toEqual([["0", 500], ["6/5", 12500.5]]);
    await act("count", { do: "count", set: { before: "up ", after: " % now" } });
    // One word later, all at once, and one by one again.
    await act("line", { do: "arrive", times: [0, 21, 30] });
    expect(await raw("line")).toMatchObject({ word_times: ["0", "7/10", "1"] });
    expect(project.sequence.layers!.find((l) => l.id === "line")!.arrives).toEqual([0, 21, 30]);
    await act("line", { do: "arrive", times: [] });
    expect(project.sequence.layers!.find((l) => l.id === "line")!.arrives).toBeUndefined();
    await act("line", { do: "arrive", times: [0, 5, 10, 15] });
    expect(await raw("line")).toMatchObject({ word_times: ["0", "1/6", "1/3", "1/2"] });
    // Without its place the number has nowhere to stand: refused in words a person can use, and nothing is lost.
    await expect(a.applyEdit(project.id, { type: "layers", ids: ["count"], act: { do: "words", words: "all of it" } })).rejects.toMatchObject({ code: "invalid_op" });
    expect(await raw("count")).toMatchObject({ text: "up {number} % now", number: { decimals: 2 } });
  });
});
