import type { EditOp } from "../../../domain/edits";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import type { EngineCaptions } from "../wire";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Captions that follow the voice: what a hand changes in the app leaves the rest of them as it was. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("captions that follow the voice, in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("keeps the look, the place and the words' times through every change by hand", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-spoken-`));
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Spoken", folder: client.defaultFolder });
    const t2 = await spawnEngine(BIN!, root);
    procs.push(t2);
    const mcp = new McpClient(t2);
    await mcp.initialize();
    const read = async () => {
      const s = await mcp.callTool<{ head_revision: number; state: { timeline: { captions: EngineCaptions } } }>("project_status", { project: id, detail: "full" });
      return { head: s.head_revision, captions: s.state.timeline.captions };
    };
    const style = { size: 90, position: { x: 960, y: 800 }, look: "pop", highlight: "#ff8800" };
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: (await read()).head,
      batch_id: "captions",
      ops: [{ op: "set_captions", captions: { style, cues: [
        { id: "a", start: "1/3", end: "2", text: "Here we go", words: ["0", "1/5", "13/25"] },
        { id: "b", start: "2", end: "4", text: "Extraordinary things", style: { look: "box" } },
      ] } }],
    });

    let seq = (await client.openProject(id)).sequence;
    const track = () => seq.captions!;
    const edit = async (op: EditOp) => void (seq = (await client.applyEdit(id, op)).sequence);
    expect(client.unsupported("spokenWord")).toBeNull();
    const at = Math.ceil(seq.fps / 3);
    expect(track().style).toMatchObject(style);
    expect(track().cues[0]).toMatchObject({ start: at, words: [0, 0.2, 0.52].map((s) => Math.ceil((1 / 3 + s) * seq.fps - 1e-6) - at) });
    expect(track().cues[1]!.style).toEqual({ look: "box" });

    const words = async () => (await read()).captions.cues.map((c) => c.words);
    const before = await words();
    await edit({ type: "captionStyle", patch: { size: 120, color: "#eeeeee" } });
    await edit({ type: "cueText", cueId: "a", text: "Here we stop" });
    await edit({ type: "cueTime", cueId: "b", end: 5 * seq.fps });
    // The whole track sent back, as an import or an undo of one does.
    // As it is, the engine finds nothing in it that is new: that nothing was lost on the way.
    await expect(edit({ type: "setCaptions", captions: track() })).rejects.toThrow(/changes nothing/);
    await edit({ type: "setCaptions", captions: { ...track(), cues: track().cues.map((c) => (c.id === "b" ? { ...c, text: "Extraordinary days" } : c)) } });
    const now = (await read()).captions;
    expect(now.style).toMatchObject({ ...style, size: 120, color: "#eeeeee" });
    expect(now.cues.map((c) => c.text)).toEqual(["Here we stop", "Extraordinary days"]);
    expect(now.cues[1]!.style).toEqual({ look: "box" });
    expect(await words()).toEqual(before);
    // Moved as it is, the words go along: their times count from the start.
    await edit({ type: "removeCue", cueId: "b" });
    await edit({ type: "cueTime", cueId: "a", start: track().cues[0]!.start + seq.fps, end: track().cues[0]!.end + seq.fps, by: seq.fps });
    expect((await words())[0]).toEqual(before[0]);

    // By hand: another look and colour, a place of the three, and off again.
    await edit({ type: "captionStyle", patch: { look: "color", highlight: "#00e0a0" } });
    expect((await read()).captions.style).toMatchObject({ look: "color", highlight: "#00e0a0" });
    await edit({ type: "captionStyle", patch: { position: "top" } });
    await edit({ type: "captionStyle", patch: { look: "none" } });
    const off = (await read()).captions.style!;
    expect([off.position, off.look]).toEqual(["top", undefined]);

    // Captions made here from speech bring the times of their words.
    await edit({ type: "setCaptions", captions: { ...track(), cues: [{ id: "new", start: 0, end: seq.fps, text: "And now", words: [0, seq.fps / 2] }] } });
    expect(await words()).toEqual([["0", "1/2"]]);
    mcp.close();
  });
});
