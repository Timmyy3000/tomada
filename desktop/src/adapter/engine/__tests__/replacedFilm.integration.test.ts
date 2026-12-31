import { versionId } from "../../../domain/versions";
import { createEditorStore } from "../../../state/store";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* A film made anew by an agent and renamed over the one on screen, on the real engine. Runs with TOMADA_MCP set and ffmpeg on PATH. */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("a film that takes another's place (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("is shown by itself, and gets no edit that was meant for the last one", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string>; rename(a: string, b: string): Promise<void> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-replaced-`));
    await fs.mkdir(`${root}/media`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4", `${root}/media/tone.wav`], { encoding: "utf8" });
    if (made.status !== 0) throw new Error(`ffmpeg failed: ${made.stderr}`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
    /** A film with clips of these names, a second each. */
    const film = async (project: string, clips: string[]) => {
      await agent.callTool("project_create", { project, width: 640, height: 360, frame_rate: "30" });
      const { hash } = await agent.callTool<{ hash: string }>("media_import", { project, path: "media/tone.wav" });
      for (const [i, id] of clips.entries()) await agent.callTool("edit_apply", { project, expected_revision: i, ops: [{ op: "add_clip", id, media: hash, stream: "audio", track: 0, start: String(i), source_in: "0", duration: "1" }] });
    };
    const inFile = async () => (await agent.callTool<{ head_revision: number; state: { timeline: { clips: { id: string; start: string }[] } } }>("project_status", { project: "film.toma", detail: "full" })).state.timeline.clips.map((c) => `${c.id} ${c.start}`);

    await film("film.toma", ["one", "two"]);
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, exportEngine: spawn });
    await client.connect();
    const store = createEditorStore(client);
    const s = () => store.getState();
    store.subscribe((n) => client.showing(n.screen === "editor" ? (n.project?.id ?? null) : null));
    await s().openProject("film.toma");
    const shown = () => s().project!.sequence.clips.map((c) => c.id);
    expect(shown()).toEqual(["one", "two"]);
    // As the editor does, in the small window too.
    const stop = client.watchChanges("film.toma", () => void s().syncExternal(), () => {});
    expect(await s().tryEdit({ type: "move", clipIds: ["two"], delta: 30 }, "Moved")).toBeNull();
    expect(s().canUndo).toBe(true);

    // As many steps, and a clip of the same name: only the engine can tell that it is another film.
    await film("new.toma", ["two", "three", "four"]);
    await fs.rename(`${root}/new.toma`, `${root}/film.toma`);
    const before = await inFile();
    expect(await s().tryEdit({ type: "move", clipIds: ["two"], delta: 30 }, "Moved")).toMatch(/your change wasn’t applied|that change wasn’t made/);
    expect(await inFile()).toEqual(before);
    await vi.waitFor(() => expect(shown()).toEqual(["two", "three", "four"]), { timeout: 10_000 });
    // The last film's steps are none of this one's: like any film just opened, it has nothing to take back.
    expect(s().undoLabel).toBeNull();
    await s().undo();
    expect(await inFile()).toEqual(before);

    // And with nobody at work in it: the window shows the next one by itself, which takes edits like any other.
    await film("again.toma", ["five"]);
    await fs.rename(`${root}/again.toma`, `${root}/film.toma`);
    await vi.waitFor(() => expect(shown()).toEqual(["five"]), { timeout: 10_000 });
    await vi.waitFor(async () => expect(await s().tryEdit({ type: "move", clipIds: ["five"], delta: 30 }, "Moved")).toBeNull(), { timeout: 10_000 });
    expect(await inFile()).toEqual(["five 1"]);

    // A version of it is open, and the next film has none but its main one: that is shown, and the app says so.
    await agent.callTool("branch_create", { project: "film.toma", name: "alt", revision: 2, title: "Shorter" });
    stop();
    await s().openProject(versionId("film.toma", "alt"));
    const stopAlt = client.watchChanges(versionId("film.toma", "alt"), () => void s().syncExternal(), () => {});
    expect(shown()).toEqual(["five"]);
    await film("last.toma", ["six"]);
    await fs.rename(`${root}/last.toma`, `${root}/film.toma`);
    await vi.waitFor(() => expect([s().project!.id, ...shown()]).toEqual(["film.toma", "six"]), { timeout: 10_000 });
    expect(s().toast?.text).toBe("This is another film now, on its main version. It has no “Shorter”.");
    stopAlt();
    client.close();
    agent.close();
  });
});
