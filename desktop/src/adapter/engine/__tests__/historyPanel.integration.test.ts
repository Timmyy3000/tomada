import { difference, inFilm, linesOf, whoOf, type HistoryRow } from "../../../domain/history";
import { createEditorStore } from "../../../state/store";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* The History panel's steps and going back, on the real engine. Runs with TOMADA_MCP set and ffmpeg on PATH. */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("the film's history (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("lists every step with whose it is, and goes to any of them and back without losing one", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-history-`));
    await fs.mkdir(`${root}/media`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2", `${root}/media/tone.wav`], { encoding: "utf8" });
    if (made.status !== 0) throw new Error(`ffmpeg failed: ${made.stderr}`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, exportEngine: spawn });
    await client.connect();
    const store = createEditorStore(client);
    const s = () => store.getState();
    store.subscribe((n) => client.showing(n.screen === "editor" ? (n.project?.id ?? null) : null));
    const { id } = await client.createProject({ name: "History", folder: client.defaultFolder });
    const { imported } = await client.importPaths(id, [`${root}/media/tone.wav`]);
    await s().openProject(id);

    const steps = async (): Promise<HistoryRow[]> => {
      const all: HistoryRow[] = [];
      for (let before: number | undefined, first = true; first || before !== undefined; first = false) {
        const page = await client.historyPage(id, before);
        all.push(...page.rows);
        before = page.next;
      }
      return all;
    };
    /** An edit through the engine that agent's calls run on. */
    const agent = async (provider: "claude" | "codex", name: string) => {
      const [head] = await steps();
      const ops = [{ op: "add_clip", id: name, media: imported[0]!.id, stream: "audio", track: 0, start: String((await clips()).length * 2), source_in: "0", duration: "1" }];
      const r = (await client.agentTools("tools/call", { name: "edit_apply", arguments: { project: id, expected_revision: head!.id, batch_id: name, label: `Added ${name}`, ops } }, undefined, provider)) as { isError?: boolean };
      expect(r.isError).toBeFalsy();
      await s().openProject(id);
    };
    const clips = async () => s().project!.sequence.clips.map((c) => c.id).sort();
    /** What the app says is in the film: the edits by their names. */
    const film = async () => {
      const rows = await steps();
      const byId = new Map(rows.map((r) => [r.id, r]));
      return [...inFilm(byId, rows[0]!.id).edits].sort((a, b) => a - b).map((n) => (byId.get(n)!.of === undefined ? byId.get(n)!.label : "back"));
    };

    await agent("claude", "one");
    await agent("codex", "two");
    await agent("claude", "three");
    const rows = await steps();
    expect(rows.map((r) => [r.kind, whoOf(r.author)])).toEqual([["edit", "claude"], ["edit", "codex"], ["edit", "claude"], ["create", "you"]]);
    expect(rows.every((r) => r.at !== undefined && Math.abs(Date.now() - r.at) < 60_000)).toBe(true);
    const [three, two, one] = rows.map((r) => r.id);
    expect(linesOf(rows).map((l) => l.name)).toEqual(["Added three", "Added two", "Added one", "Project created"]);
    expect(difference(new Map(rows.map((r) => [r.id, r])), three!, one!)?.out.map((r) => r.label)).toEqual(["Added three", "Added two"]);

    // Back to the first, one step, which one Undo takes back; Redo makes it again.
    expect(await s().goTo(one!, "one")).toBe(true);
    expect([await clips(), await film()]).toEqual([["one"], ["Added one", "back"]]);
    expect(await s().goTo(one!, "one")).toBe(false);
    expect(await s().undo()).toBe(true);
    expect([await clips(), await film()]).toEqual([["one", "three", "two"], ["Added one", "Added two", "Added three"]]);
    expect(await s().redo()).toBe(true);
    expect([await clips(), await film()]).toEqual([["one"], ["Added one", "back"]]);
    // To one that is out of the film.
    expect(await s().goTo(two!, "two")).toBe(true);
    expect([await clips(), await film()]).toEqual([["one", "two"], ["Added one", "Added two", "back"]]);

    // Undone with an edit before it, then put out of Redo's reach: brought back as it was.
    await s().edit({ type: "delete", clipIds: ["one"] }, "Deleted one", "Delete one");
    await s().goTo(three!, "three");
    expect(await clips()).toEqual(["one", "three", "two"]);
    await s().edit({ type: "delete", clipIds: ["two"] }, "Deleted two", "Delete two");
    expect(await clips()).toEqual(["one", "three"]);
    for (let i = 0; i < 3; i++) expect(await s().undo()).toBe(true);
    expect(await clips()).toEqual(["one", "two"]);
    await s().edit({ type: "move", clipIds: ["one"], delta: 5 }, "Moved one", "Move one");
    expect(await s().bringBack()).toBe(true);
    expect(await clips()).toEqual(["one", "three"]);

    // The start, and everything is still listed.
    const before = (await steps()).length;
    expect(await s().goTo(0, "the start")).toBe(true);
    expect([await clips(), await film()]).toEqual([[], ["back"]]);
    expect(await steps()).toHaveLength(before + 1);
    client.close();
  });

  it("doesn't move an animated group twice when going back has brought its move back already", async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; copyFile(from: string, to: string): Promise<void>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-twice-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true });
    await client.connect();
    const store = createEditorStore(client);
    const s = () => store.getState();
    const { id } = await client.createProject({ name: "Twice", folder: client.defaultFolder });
    const agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
    const { hash: font } = await agent.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" });
    const { head_revision } = await agent.callTool<{ head_revision: number }>("project_status", { project: id });
    const text = (name: string, y: number) => ({ op: "add_text", id: name, text: name, font, size_px: 60, color: "#ffffff", x: 100, y, start: "0", duration: "4", group: "page" });
    const keys = [{ property: "scale", keys: [{ at: "1", value: 1 }, { at: "3", value: 2 }] }];
    await agent.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: "page", ops: [text("one", 100), text("two", 300), { op: "set_group", group: "page", keyframes: keys }] });
    await s().openProject(id);
    const film = () => {
      const { layers, layerGroups } = s().project!.sequence;
      return [layers!.map((l) => l.start), layerGroups![0]!.keyframes![0]!.keys.map((k) => k.at)];
    };
    // By so many frames: made again on top of itself, it would be at 60.
    expect(await s().edit({ type: "layers", ids: [], group: "page", act: { do: "shift", by: 30 } }, "Moved page", "Move page")).toBe(true);
    expect(await s().edit({ type: "layers", ids: ["two"], act: { do: "opacity", to: 50 } }, "Faded two", "Fade two")).toBe(true);
    const [second] = (await client.historyPage(id)).rows;
    const moved = [[30, 30], [60, 120]];
    expect(film()).toEqual(moved);
    await s().undo();
    await s().undo();
    expect(film()).toEqual([[0, 0], [30, 90]]);
    expect(await s().goTo(second!.id, "“Faded two”")).toBe(true);
    expect(film()).toEqual(moved);
    expect(await s().bringBack()).toBe(false);
    expect(film()).toEqual(moved);
    expect(s().toast?.text).toBe("There’s nothing undone left to bring back.");
    agent.close();
    client.close();
  });
});
