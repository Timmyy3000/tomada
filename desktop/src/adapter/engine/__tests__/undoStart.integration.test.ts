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
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Undo", folder: client.defaultFolder });
    const { imported } = await client.importPaths(id, [`${root}/media/tone.wav`]);
    const agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
    const byAgent = async (name: string, label: string, track: number) => {
      const { head_revision } = await agent.callTool<{ head_revision: number }>("project_status", { project: id });
      const ops = Array.from({ length: MANY }, (_, i) => ({ op: "add_clip", id: `${name}${i}`, media: imported[0]!.id, stream: "audio", track, start: String(i), source_in: "0", duration: "1" }));
      await agent.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: name, label, ops });
    };
    await byAgent("before", "music", 0);

    const store = createEditorStore(client);
    const s = () => store.getState();
    // As App.tsx does.
    store.subscribe((n) => client.showing(n.screen === "editor" ? (n.project?.id ?? null) : null));
    const count = (name: string) => s().project!.sequence.clips.filter((c) => c.id.startsWith(name)).length;
    await s().openProject(id);
    expect(s().undoLabel).toBeNull();
    // One edit, Undo ten times, one edit.
    await s().edit({ type: "delete", clipIds: ["before0"] }, "Deleted a tone", "Delete a tone");
    expect(count("before")).toBe(MANY - 1);
    for (let i = 0; i < 10; i++) await s().undo();
    expect(s().toast?.text).toBe("That's how it was when you opened it.");
    expect(count("before")).toBe(MANY);
    await s().edit({ type: "move", clipIds: [`before${MANY - 1}`], delta: 30 }, "Moved a tone", "Move a tone");
    expect(count("before")).toBe(MANY);
    // The edit undone first can still be brought back, on top of the later one, and that is one step.
    expect(s()).toMatchObject({ canRedo: false, canBringBack: true, toast: { offer: "bringBack" } });
    expect(await s().bringBack()).toBe(true);
    expect(count("before")).toBe(MANY - 1);
    await s().undo();
    expect(count("before")).toBe(MANY);

    // The agent's step, made while the project is open, is taken back; the status says what left.
    await byAgent("later", "voice, music and effects", 1);
    await s().openProject(id);
    expect(count("later")).toBe(MANY);
    await s().undo();
    expect(count("later")).toBe(0);
    expect(s().toast).toMatchObject({ text: `Took back \u201cvoice, music and effects\u201d: ${MANY} sound clips.`, offer: "redo" });
    // A setting of the track it left empty doesn't end Redo, and stays.
    const empty = { type: "track", trackId: "A2", patch: { muted: true } } as const;
    if (s().project!.sequence.tracks.some((t) => t.id === "A2")) await s().edit(empty, "Muted A2", "Mute A2");
    expect(s().canRedo).toBe(true);
    expect(await s().redo()).toBe(true);
    expect(count("later")).toBe(MANY);
    // And made again, it is taken back and made again like any step.
    await s().undo();
    expect(count("later")).toBe(0);
    await s().redo();
    expect(count("later")).toBe(MANY);

    // Opened again after an edit elsewhere: Undo starts from there.
    s().goHome();
    await byAgent("away", "while closed", 2);
    await s().openProject(id);
    expect(await s().undo()).toBe(false);
    expect(count("away")).toBe(MANY);

    // A project just made was never opened: all that was done in it can be taken back.
    const made2 = await client.createProject({ name: "New", folder: client.defaultFolder });
    const two = await client.importPaths(made2.id, [`${root}/media/tone.wav`]);
    const put = insertOps(made2.sequence, two.imported[0]!, 0, 0, 30);
    if (!put.ok) throw new Error(put.reason);
    expect((await client.applyEdit(made2.id, put.op)).sequence.clips).toHaveLength(1);
    expect((await client.undo(made2.id))?.sequence.clips).toEqual([]);
    client.close();
  });
});
