import { afterAll, describe, expect, it } from "vitest";
import type { LayerAct } from "../../../domain/layerEdits";
import { EngineClient } from "../engineClient";
import { compareVersions, EXPECTED_ENGINE_CONTRACT } from "../../host/engineVersion";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* What a hand does to something in a group that moves lands where the hand lets go: measured by the engine itself. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}
interface Box {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

describe.skipIf(!BIN || compareVersions(EXPECTED_ENGINE_CONTRACT, "0.44.0") < 0)("by hand in a group that moves (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("moves, resizes and turns what is in it as the hand did, at scale 2, turned, on the way between two keys", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-hand-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Hand", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const { hash: font } = await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" });
    let batch = 0;
    const agent = async (...ops: object[]) => {
      const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
      await mcp.callTool("edit_apply", { project: id, expected_revision: head_revision, batch_id: `h${++batch}`, ops });
      await client.openProject(id);
    };
    const lane = (property: string, ...keys: [string, unknown][]) => ({ property, keys: keys.map(([at, value]) => ({ at, value, ease: "smooth" })) });
    const text = (name: string, y: number, group: string) => ({ op: "add_text", id: name, text: name, font, size_px: 60, color: "#ffffff", x: 900, y, start: "0", duration: "8", group });
    // The page at twice the size and turned by 30° from 3 s on, with an anchor of its own; the card in it turns a little too.
    await agent(
      text("Heading", 420, "page"),
      text("Price", 560, "page/card"),
      text("Role", 640, "page/card"),
      { op: "set_group", group: "page", anchor: { x: -120, y: 40 }, keyframes: [lane("scale", ["1", 1], ["3", 2]), lane("rotation", ["1", 0], ["3", 30]), lane("position", ["1", { x: 0, y: 0 }], ["7/3", { x: 90, y: -35 }])] },
      { op: "set_group", group: "page/card", keyframes: [lane("rotation", ["2", 0], ["4", -12])] },
    );
    const corners = async (layer: string, frame: number) => {
      const { items } = await mcp.callTool<{ items: { layer?: string; bounds: Box; corners: [number, number][] }[] }>("layer_inspect", { project: id, frame });
      return items.find((i) => i.layer === layer)!.corners;
    };
    const hand = (ids: string[], act: LayerAct, group?: string) => client.applyEdit(id, { type: "layers", ids, group, act });
    const near = (got: [number, number][], want: [number, number][], what: string) => got.forEach(([x, y], i) => expect(Math.hypot(x - want[i]![0], y - want[i]![1]), `${what}, corner ${i}: ${x}, ${y} for ${want[i]}`).toBeLessThan(0.6));

    // At rest, on the way (between two frames of the keys), and settled.
    for (const frame of [10, 57, 150]) {
      for (const layer of ["Heading", "Price"]) {
        const was = await corners(layer, frame);
        await hand([layer], { do: "move", dx: 83, dy: -41, at: frame });
        near(await corners(layer, frame), was.map(([x, y]) => [x + 83, y - 41]), `${layer} moved at ${frame}`);
        const from = await corners(layer, frame);
        // Bigger by half about its first corner as it is in the picture. `about` is given from the layer's own place.
        const l = (await client.openProject(id)).sequence.layers!.find((x) => x.id === layer)!;
        const [cx, cy] = from[0]!;
        await hand([layer], { do: "grow", by: 1.5, about: { x: cx - l.x, y: cy - l.y }, at: frame });
        near(await corners(layer, frame), from.map(([x, y]) => [cx + (x - cx) * 1.5, cy + (y - cy) * 1.5]), `${layer} grown at ${frame}`);
        const upright = await corners(layer, frame);
        const [mx, my] = [(upright[0]![0] + upright[2]![0]) / 2, (upright[0]![1] + upright[2]![1]) / 2];
        const [s, c] = [Math.sin(Math.PI / 9), Math.cos(Math.PI / 9)];
        await hand([layer], { do: "turn", by: 20, at: frame });
        near(await corners(layer, frame), upright.map(([x, y]) => [mx + (x - mx) * c - (y - my) * s, my + (x - mx) * s + (y - my) * c]), `${layer} turned at ${frame}`);
        for (let i = 0; i < 3; i++) await client.undo(id);
      }
      // The card as one, in a page that moves; and two of its words together.
      const was = [await corners("Price", frame), await corners("Role", frame)];
      await hand(["Price", "Role"], { do: "move", dx: -60, dy: 25, at: frame }, "page/card");
      near(await corners("Role", frame), was[1]!.map(([x, y]) => [x - 60, y + 25]), `the card moved at ${frame}`);
      await client.undo(id);
      // All of the page moves by its own numbers: what is in it goes exactly as far.
      await hand([], { do: "move", dx: 40, dy: 10, at: frame }, "page");
      near(await corners("Price", frame), was[0]!.map(([x, y]) => [x + 40, y + 10]), `the page moved at ${frame}`);
      await client.undo(id);
    }
    // What a group stretches more one way than the other can be moved, but not turned.
    await agent({ op: "set_group", group: "page", keyframes: [lane("scale", ["0", { x: 2, y: 1 }]), lane("rotation", ["0", 0])] });
    const was = await corners("Heading", 10);
    await hand(["Heading"], { do: "move", dx: 50, dy: 50, at: 10 });
    near(await corners("Heading", 10), was.map(([x, y]) => [x + 50, y + 50]), "moved in a stretched group");
    await expect(hand(["Heading"], { do: "turn", by: 10, at: 10 })).rejects.toThrow("stretches it");
    // Parts of a group that move apart have no one way back.
    await expect(hand(["Heading", "Price", "Role"], { do: "grow", by: 2, about: { x: 0, y: 0 }, at: 150 }, "page")).rejects.toThrow("Change one of them at a time");
    mcp.close();
  });
});
