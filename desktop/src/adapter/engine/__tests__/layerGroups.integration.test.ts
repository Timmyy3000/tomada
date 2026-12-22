import { afterAll, describe, expect, it } from "vitest";
import type { LayerAct } from "../../../domain/layerEdits";
import { groupsOf, ownState } from "../../../domain/layers";
import { EngineClient } from "../engineClient";
import { plainError } from "../errors";
import { compareVersions, EXPECTED_ENGINE_CONTRACT } from "../../host/engineVersion";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Groups as the engine stores them (docs/groups.md). Runs with TOMADA_MCP set to one of contract 0.44 or later. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  copyFile(from: string, to: string): Promise<void>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN || compareVersions(EXPECTED_ENGINE_CONTRACT, "0.44.0") < 0)("groups in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("reads a page with a card and its keys, and hides and locks each as one", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-groups-`));
    await fs.copyFile("../fixtures/fonts/Inter-Bold.otf", `${root}/font.otf`);
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Page", folder: client.defaultFolder });
    const mcp = new McpClient(await spawn());
    await mcp.initialize();
    const { hash: font } = await mcp.callTool<{ hash: string }>("asset_import", { project: id, path: "font.otf", kind: "font" });
    const { head_revision } = await mcp.callTool<{ head_revision: number }>("project_status", { project: id });
    const text = (name: string, x: number, group?: string) => ({ op: "add_text", id: name, text: name, font, size_px: 60, color: "#ffffff", x, y: 90, start: "0", duration: "4", ...(group ? { group } : {}) });
    await mcp.callTool("edit_apply", {
      project: id,
      expected_revision: head_revision,
      batch_id: "a",
      ops: [
        text("heading", 20, "page"),
        text("title", 200, "page/card"),
        text("price", 400, "page/card"),
        text("alone", 600),
        { op: "set_group", group: "page", anchor: { x: -400, y: -200 }, keyframes: [{ property: "scale", keys: [{ at: "1", value: 1 }, { at: "3", value: 2.5, ease: "smooth" }] }, { property: "position", keys: [{ at: "1", value: { x: 0, y: 0 } }, { at: "3", value: { x: 300, y: 120 } }] }] },
      ],
    });
    let seq = (await client.openProject(id)).sequence;
    const bars = () => groupsOf(seq.layers!, seq.fps).map((b) => [b.label, b.group, b.layers.length]);
    expect(bars()).toEqual([["page", "page", 3], ["alone", undefined, 1]]);
    const page = seq.layerGroups!.find((g) => g.path === "page")!;
    expect(page.anchor).toEqual({ x: -400, y: -200 });
    expect(page.keyframes!.map((k) => [k.property, k.keys.map((x) => [x.at, x.value])])).toEqual([["position", [[30, { x: 0, y: 0 }], [90, { x: 300, y: 120 }]]], ["scale", [[30, 100], [90, 250]]]]);

    const flag = async (patch: { hidden?: boolean; locked?: boolean }, groups: string[], ids: string[] = []) => (seq = (await client.applyEdit(id, { type: "layerState", ids, groups, patch })).sequence);
    const now = (key: "hidden" | "locked") => seq.layers!.map((l) => (l[key] ? 1 : 0) + (ownState(l, key) ? 1 : 0));
    // A card hidden, then its page: shown again, all of it shows.
    await flag({ hidden: true }, ["page/card"]);
    await flag({ hidden: true }, [], ["heading"]);
    await flag({ hidden: true }, ["page"]);
    expect(now("hidden")).toEqual([2, 1, 1, 0]);
    await flag({ hidden: false }, ["page"]);
    expect(now("hidden")).toEqual([0, 0, 0, 0]);
    // The same for locks, which open from the outside in.
    await flag({ locked: true }, [], ["title"]);
    await flag({ locked: true }, ["page/card"]);
    await flag({ locked: true }, ["page"]);
    expect(now("locked")).toEqual([1, 2, 1, 0]);
    const why = (p: Promise<unknown>) => p.then(() => "taken", (e: unknown) => plainError(e).text);
    expect(await why(client.applyEdit(id, { type: "removeLayers", ids: ["price"] }))).toBe("The group \"page/card\" is locked. Unlock it first.");
    // Another client, as after a restart, reads the same.
    const again = new EngineClient(await spawn(), root, { mediaPresent: async () => true, now: () => 1 });
    seq = (await again.openProject(id)).sequence;
    expect(now("locked")).toEqual([1, 2, 1, 0]);
    await flag({ locked: false }, ["page"]);
    expect(now("locked")).toEqual([0, 0, 0, 0]);
    // Moved in time and in the frame, ended sooner, and gone: each one edit of the group, its keys and anchor with it.
    const whole = async (act: LayerAct) => (seq = (await client.applyEdit(id, { type: "layers", ids: [], group: "page", act })).sequence);
    const scale = () => seq.layerGroups!.find((g) => g.path === "page")!.keyframes!.find((k) => k.property === "scale")!.keys.map((k) => k.at);
    await whole({ do: "shift", by: 15 });
    expect([seq.layers!.map((l) => [l.start, l.end]), scale()]).toEqual([[[15, 135], [15, 135], [15, 135], [0, 120]], [45, 105]]);
    await whole({ do: "move", dx: 30, dy: -10 });
    expect([seq.layers!.map((l) => l.x), seq.layerGroups!.find((g) => g.path === "page")!.anchor]).toEqual([[50, 230, 430, 600], { x: -370, y: -210 }]);
    await whole({ do: "trim", edge: "end", by: -20 });
    expect(seq.layers!.map((l) => l.end)).toEqual([115, 115, 115, 120]);
    seq = (await client.applyEdit(id, { type: "removeLayers", ids: [], group: "page" })).sequence;
    expect([seq.layers!.map((l) => l.id), seq.layerGroups]).toEqual([["alone"], undefined]);
    seq = (await client.undo(id))!.sequence;
    expect([seq.layers!.length, scale()]).toEqual([4, [45, 105]]);
    for (let i = 0; i < 3; i++) seq = (await client.undo(id))!.sequence;
    expect([seq.layers!.map((l) => l.start), scale()]).toEqual([[0, 0, 0, 0], [30, 90]]);
    // One edit, one undo.
    seq = (await client.undo(id))!.sequence;
    expect(now("locked")).toEqual([1, 2, 1, 0]);
    mcp.close();
  });
});
