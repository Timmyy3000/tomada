import { afterAll, describe, expect, it } from "vitest";
import { insertOps } from "../../../features/timeline/editMath";
import { planOf } from "../../../features/viewer/picturePlan";
import { compareVersions, EXPECTED_ENGINE_CONTRACT } from "../../host/engineVersion";
import { EngineClient } from "../engineClient";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Images as the engine has them (docs/pictures.md). Runs with TOMADA_MCP set to one of contract 0.48 or later. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
  writeFile(p: string, data: string, encoding: "base64"): Promise<void>;
}
/** One pixel, half transparent. */
const DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DQAAAEgQGALFXOsAAAAABJRU5ErkJggg==";

describe.skipIf(!BIN || compareVersions(EXPECTED_ENGINE_CONTRACT, "0.48.0") < 0)("images in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("imports one, places it, makes it longer than any file, splits it and takes it all back", async () => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-pictures-`));
    await fs.writeFile(`${root}/logo.png`, DOT, "base64");
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
    await client.connect();
    const { id } = await client.createProject({ name: "Pictures", folder: client.defaultFolder });
    const { imported, rejected } = await client.importPaths(id, [`${root}/logo.png`]);
    expect(rejected).toEqual([]);
    const logo = imported[0]!;
    expect(logo).toMatchObject({ kind: "image", clear: true, hasAudio: false, width: 1, height: 1 });
    let { sequence: seq } = await client.openProject(id);
    expect(logo.duration).toBe(5 * seq.fps);

    const placed = insertOps(seq, logo, 30, 0, logo.duration);
    if (!placed.ok) throw new Error(placed.reason);
    seq = (await client.applyEdit(id, placed.op)).sequence;
    const clip = () => seq.clips.map((c) => [c.start, c.duration, c.sourceIn, c.still, c.framing]);
    expect(clip()).toEqual([[30, 150, 0, true, "fit"]]);
    const name = seq.clips[0]!.id;
    seq = (await client.applyEdit(id, { type: "trim", clipId: name, edge: "end", delta: 3000 })).sequence;
    seq = (await client.applyEdit(id, { type: "trim", clipId: name, edge: "start", delta: -30 })).sequence;
    expect(clip()).toEqual([[0, 3180, 0, true, "fit"]]);
    seq = (await client.applyEdit(id, { type: "split", clipIds: [name], at: 100 })).sequence;
    expect(clip()).toEqual([[0, 100, 0, true, "fit"], [100, 3080, 0, true, "fit"]]);
    // The viewer knows all of what the engine says of it: it draws the image itself.
    const picture = await client.openProject(id).then(() => client.enginePicture(id));
    if (picture) expect(planOf(picture.state, picture.fps).engineOnly(0, 3180)).toBe(false);
    for (let i = 0; i < 4; i++) seq = (await client.undo(id))!.sequence;
    expect(clip()).toEqual([]);
  });
});
