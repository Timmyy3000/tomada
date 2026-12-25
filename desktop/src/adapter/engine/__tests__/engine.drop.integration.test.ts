import type { Project } from "../../../domain/types";
import { insertOps, placeAssetsOps } from "../../../features/timeline/editMath";
import { EngineClient } from "../engineClient";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Drops against the real engine (set TOMADA_MCP, see engine.integration.test.ts).
 * Covers the engine side of drag and drop: edits that overlap in time, and a
 * drop of several files committed as one undo step.
 */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string): Promise<unknown>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
  access(p: string): Promise<void>;
}

describe.skipIf(!BIN)("drops against the real engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let fs: Fs;
  let root: string;
  let t: NodeTransport;
  let a: EngineClient;
  let project: Project;

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-drop-`));
    await fs.mkdir(`${root}/media`);
    // Three different files (different lengths, so different bytes): a batch of three.
    await Promise.all([1, 2, 3].map((s) => makeClip(`${root}/media/broll-${s}.mp4`, s)));
    t = await spawnEngine(BIN!, root);
    a = new EngineClient(t, root, { mediaPresent: (p) => fs.access(p).then(() => true, () => false) });
    await a.connect();
    project = await a.createProject({ name: "Drops", folder: root });
    const r = await a.importPaths(project.id, [1, 2, 3].map((s) => `${root}/media/broll-${s}.mp4`));
    expect(r.rejected).toEqual([]);
    project = await a.openProject(project.id);
  }, 120_000);

  afterAll(async () => {
    t?.close();
    await t?.exited;
    if (root) await fs.rm(root, { recursive: true, force: true });
  });

  it("an import of the app's own isn't taken for someone else's change", async () => {
    const heard = vi.fn();
    const stop = a.watchChanges(project.id, heard, () => {});
    try {
      await makeClip(`${root}/media/late.mp4`, 4);
      // The watch is up, and its first look is behind us.
      await vi.waitFor(async () => expect(await a.changedElsewhere(project.id)).toBe(false), { timeout: 5000 });
      expect((await a.importPaths(project.id, [`${root}/media/late.mp4`])).rejected).toEqual([]);
      // The engine tells of it within about a second.
      await vi.waitFor(() => expect(heard).toHaveBeenCalled(), { timeout: 10_000 });
      expect(await a.changedElsewhere(project.id)).toBe(false);
    } finally {
      stop?.();
      project = await a.openProject(project.id);
    }
  });

  it("two edits sent at once both land: the second waits for the first instead of hitting a stale revision", async () => {
    const [m1, m2] = project.media;
    const first = insertOps(project.sequence, m1!, 0, 0, m1!.duration, "V1");
    const second = insertOps(project.sequence, m2!, 200, 0, m2!.duration, "V1");
    if (!first.ok || !second.ok) throw new Error("planning failed");
    // A drop released while the previous drop's edit_apply is still in flight.
    const results = await Promise.allSettled([a.applyEdit(project.id, first.op), a.applyEdit(project.id, second.op)]);
    expect(results.map((r) => (r.status === "rejected" ? String((r.reason as { code?: string }).code) : "ok"))).toEqual(["ok", "ok"]);
    const now = await a.openProject(project.id);
    expect(now.sequence.clips.filter((c) => c.trackId === "V1").map((c) => c.start)).toEqual([0, 200]);
    // Clean up: two undo steps.
    await a.undo(project.id);
    await a.undo(project.id);
    project = await a.openProject(project.id);
    expect(project.sequence.clips).toEqual([]);
  });

  it("a drop of three files at 0:01 on V1 is one edit: back to back, sound linked, one undo removes all", async () => {
    const plan = placeAssetsOps(project.sequence, project.media, 30, "V1");
    if (!plan.ok) throw new Error(plan.reason);
    const r = await a.applyEdit(project.id, plan.op);
    const pictures = r.sequence.clips.filter((c) => c.trackId === "V1").sort((x, y) => x.start - y.start);
    const sounds = r.sequence.clips.filter((c) => c.trackId === "A1").sort((x, y) => x.start - y.start);
    expect(pictures.map((c) => [c.start, c.duration])).toEqual([
      [30, 30],
      [60, 60],
      [120, 90],
    ]);
    expect(sounds.map((c) => c.start)).toEqual([30, 60, 120]);
    expect(pictures.map((c) => c.linkId)).toEqual(sounds.map((c) => c.linkId));
    const undone = await a.undo(project.id);
    expect(undone?.sequence.clips).toEqual([]);
  });
});
