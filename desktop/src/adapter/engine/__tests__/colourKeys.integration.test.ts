import { createEditorStore } from "../../../state/store";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* A text whose colour has keys, changed by hand on the real engine. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

describe.skipIf(!BIN)("colour keys by hand (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("keeps them when the words, the size, the place and the time of a text change, and after an undo", async ({ skip }) => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-colour-`));
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
    await agent.callTool("project_create", { project: "film.toma", width: 640, height: 360, frame_rate: "30" });
    const text = { op: "add_text", id: "sale", text: "Sale", font: "DM Sans 700", x: 100, y: 120, size_px: 60, color: "#ffffff" };
    await agent.callTool("edit_apply", { project: "film.toma", expected_revision: 0, ops: [text, { op: "set_layer", layer: "sale", start: "0", duration: "4" }] });
    const keys = [{ at: "0", value: "#ff0000", ease: "smooth" }, { at: "2", value: "#0000ff", ease: "linear" }];
    try {
      await agent.callTool("edit_apply", { project: "film.toma", expected_revision: 1, ops: [{ op: "set_keyframes", layer: "sale", property: "color", keys }] });
    } catch (e) {
      // An engine from before them.
      if (/color/.test((e as Error).message)) return skip();
      throw e;
    }
    type Kept = { text: string; keyframes: { property: string; keys: { at: string; value: string }[] }[] };
    const kept = async () => {
      const [l] = (await agent.callTool<{ state: { layers: Kept[] } }>("project_status", { project: "film.toma", detail: "full" })).state.layers;
      return [l!.text, ...l!.keyframes.find((k) => k.property === "color")!.keys.map((k) => `${Number(k.at)} ${k.value}`)];
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, exportEngine: spawn });
    await client.connect();
    const store = createEditorStore(client);
    await store.getState().openProject("film.toma");
    const layer = () => store.getState().project!.sequence.layers![0]!;
    expect(layer()).toMatchObject({ colors: ["#ff0000", "#0000ff"], keys: { color: [0, 60] } });
    const act = (what: object) => store.getState().tryEdit({ type: "layers", ids: ["sale"], act: what } as never, "Changed");
    for (const what of [{ do: "words", words: "Sold" }, { do: "size", size: 80 }, { do: "place", x: 30 }, { do: "shift", by: 30 }]) expect(await act(what)).toBeNull();
    expect(await kept()).toEqual(["Sold", "0 #ff0000", "2 #0000ff"]);
    expect(await act({ do: "trim", edge: "end", by: -90 })).toBeNull();
    expect(await kept()).toEqual(["Sold", "0 #ff0000", "1 #0000ff"]);
    expect(layer()).toMatchObject({ words: "Sold", colors: ["#ff0000", "#0000ff"], keys: { color: [30, 60] } });
    await store.getState().undo();
    expect(await kept()).toEqual(["Sold", "0 #ff0000", "2 #0000ff"]);
    client.close();
    agent.close();
  });
});
