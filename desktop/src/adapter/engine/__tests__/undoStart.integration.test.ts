import { insertOps } from "../../../features/timeline/editMath";
import { createEditorStore } from "../../../state/store";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Undo never takes back what was there when the project was opened, and nothing undone is lost to a later edit. Runs with TOMADA_MCP set and ffmpeg on PATH. */
const BIN = env("TOMADA_MCP");
const MANY = 68;

describe.skipIf(!BIN)("undo and the project's opening (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("stops where the project was opened, and brings everything undone back", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-undo-`));
    await fs.mkdir(`${root}/media`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2", `${root}/media/tone.wav`], { encoding: "utf8" });
    if (made.status !== 0) throw new Error(`ffmpeg failed: ${made.stderr}`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const start = async () => {
      const c = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
      await c.connect();
      const store = createEditorStore(c);
      // As App.tsx does.
      store.subscribe((n) => c.showing(n.screen === "editor" ? (n.project?.id ?? null) : null));
      return { c, s: () => store.getState() };
    };
    const { c: client, s } = await start();
    const { id } = await client.createProject({ name: "Undo", folder: client.defaultFolder });
    const { imported } = await client.importPaths(id, [`${root}/media/tone.wav`]);
    const agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
    const head = async () => (await agent.callTool<{ head_revision: number }>("project_status", { project: id })).head_revision;
    const byAgent = async (name: string, label: string, track: number) => {
      const ops = Array.from({ length: MANY }, (_, i) => ({ op: "add_clip", id: `${name}${i}`, media: imported[0]!.id, stream: "audio", track, start: String(i), source_in: "0", duration: "1" }));
      await agent.callTool("edit_apply", { project: id, expected_revision: await head(), batch_id: name, label, ops });
    };
    const count = (name: string, of = s) => of().project!.sequence.clips.filter((c) => c.id.startsWith(name)).length;
    /** On a track with nothing on it, and a revision of its own. */
    const mute = async (of = s) => {
      const track = of().project!.sequence.tracks.find((t) => t.id === "A1")!;
      expect(of().project!.sequence.clips.some((c) => c.trackId === "A1")).toBe(false);
      const was = await head();
      expect(await of().edit({ type: "track", trackId: "A1", patch: { muted: !track.muted } }, "Muted A1", "Mute A1")).toBe(true);
      expect(await head()).toBe(was + 1);
    };
    await byAgent("before", "music", 0);

    await s().openProject(id);
    expect(s().undoLabel).toBeNull();
    // One edit, Undo ten times, one edit.
    await s().edit({ type: "delete", clipIds: ["before0"] }, "Deleted a tone", "Delete a tone");
    expect(count("before")).toBe(MANY - 1);
    for (let i = 0; i < 10; i++) await s().undo();
    expect(s().toast?.text).toBe("That’s how it was when you opened it.");
    expect(count("before")).toBe(MANY);
    await s().edit({ type: "move", clipIds: [`before${MANY - 1}`], delta: 30 }, "Moved a tone", "Move a tone");
    expect(count("before")).toBe(MANY);
    // The edit undone first can still be brought back, on top of the later one, and that is one step.
    expect(s()).toMatchObject({ canRedo: false, toast: { offer: "bringBack" } });
    expect(await s().bringBack()).toBe(true);
    expect(count("before")).toBe(MANY - 1);
    await s().undo();
    expect(count("before")).toBe(MANY);

    // Out of the way, for the next part to have an empty track.
    await s().edit({ type: "delete", clipIds: s().project!.sequence.clips.map((c) => c.id) }, "Deleted all", "Delete all");

    // The agent's step, made while the project is open, is taken back; the status says what left.
    await byAgent("later", "voice, music and effects", 0);
    await s().openProject(id);
    expect(count("later")).toBe(MANY);
    await s().undo();
    expect(count("later")).toBe(0);
    expect(s().toast).toMatchObject({ text: `Took back \u201cvoice, music and effects\u201d: ${MANY} sound clips.`, offer: "redo" });
    // A setting of the track it left empty doesn't end Redo, and stays.
    await mute();
    expect(s().canRedo).toBe(true);
    expect(await s().redo()).toBe(true);
    expect(count("later")).toBe(MANY);
    // The status that offered it is over: its Redo would be one step more.
    expect(s().toast?.offer).toBeUndefined();
    // And made again, it is taken back and made again like any step.
    await s().undo();
    expect(count("later")).toBe(0);

    // Undone, then opened by an app that has just been started: a setting of the empty track doesn't end it there either.
    s().goHome();
    const two = await start();
    await two.s().openProject(id);
    expect(two.s().canRedo).toBe(true);
    await mute(two.s);
    expect(two.s().canRedo).toBe(true);
    // Started once more, after that: Redo is offered as soon as the history has been read, and it comes back.
    const three = await start();
    await three.s().openProject(id);
    await vi.waitFor(() => expect(three.s().canRedo).toBe(true));
    expect(await three.s().bringBack()).toBe(true);
    expect(count("later", three.s)).toBe(MANY);
    three.c.close();
    two.c.close();

    // Home and straight back: the edits made before can still be undone, with an agent's among them.
    await s().openProject(id);
    s().goHome();
    await s().openProject(id);
    await s().edit({ type: "delete", clipIds: ["later0"] }, "Deleted a tone", "Delete a tone");
    await byAgent("among", "more music", 1);
    await s().openProject(id);
    s().goHome();
    await s().openProject(id);
    expect(await s().undo()).toBe(true);
    expect(count("among")).toBe(0);
    expect(await s().undo()).toBe(true);
    expect(count("later")).toBe(MANY);
    expect(await s().undo()).toBe(false);

    // An undo by the agent is one to redo here, by the menu as by the key.
    await s().edit({ type: "delete", clipIds: ["later1"] }, "Deleted a tone", "Delete a tone");
    // It says which: a plain undo by an agent leaves the person's edit alone.
    const deleted = await head();
    await expect(agent.callTool("edit_undo", { project: id, expected_revision: deleted })).rejects.toThrow("not by you");
    await agent.callTool("edit_undo", { project: id, expected_revision: deleted, from: deleted });
    await s().openProject(id);
    expect(s().canRedo).toBe(true);
    expect(await s().redo()).toBe(true);
    expect(count("later")).toBe(MANY - 1);

    // Opened again after an edit elsewhere: Undo starts from there.
    s().goHome();
    await byAgent("away", "while closed", 2);
    await s().openProject(id);
    expect(await s().undo()).toBe(false);
    expect(count("away")).toBe(MANY);

    // What doesn't fit any more stays, and what was undone before it comes back.
    await s().edit({ type: "delete", clipIds: ["away0"] }, "Deleted a tone", "Delete a tone");
    await s().undo();
    await s().edit({ type: "move", clipIds: [`away${MANY - 1}`], delta: 30 }, "Moved a tone", "Move a tone");
    await s().undo();
    await s().edit({ type: "delete", clipIds: [`away${MANY - 1}`] }, "Deleted the last", "Delete the last");
    expect(await s().bringBack()).toBe(true);
    expect(s().project!.sequence.clips.some((c) => c.id === "away0")).toBe(false);
    // The move still doesn't fit; what was undone long before does, the agent's music.
    expect(await s().bringBack()).toBe(true);
    expect(count("among")).toBe(MANY);
    // Only what doesn't fit is left: that is said, and nothing changes.
    const before = await head();
    expect(await s().bringBack()).toBe(false);
    expect(s().toast?.text).toMatch(/^It doesn’t fit with what you changed since\./);
    expect(await head()).toBe(before);

    // A project just made was never opened: all that was done in it can be taken back.
    const made2 = await client.createProject({ name: "New", folder: client.defaultFolder });
    const files = await client.importPaths(made2.id, [`${root}/media/tone.wav`]);
    const put = insertOps(made2.sequence, files.imported[0]!, 0, 0, 30);
    if (!put.ok) throw new Error(put.reason);
    expect((await client.applyEdit(made2.id, put.op)).sequence.clips).toHaveLength(1);
    expect((await client.undo(made2.id))?.sequence.clips).toEqual([]);
    client.close();
  });
});
