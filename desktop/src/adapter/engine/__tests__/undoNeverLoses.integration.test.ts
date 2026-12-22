import { createEditorStore } from "../../../state/store";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Nothing undone is out of reach, whatever is pressed: two ways the app once got stuck, and random runs. Runs with
 * TOMADA_MCP set and ffmpeg on PATH. TOMADA_UNDO_SEED repeats one random run.
 */
const BIN = env("TOMADA_MCP");
const RUNS = 200;
const MANY = 68;

/** mulberry32: the same numbers for the same seed. */
const random = (seed: number) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

describe.skipIf(!BIN)("what is undone can always come back (TOMADA_MCP)", { timeout: 240_000 }, () => {
  const procs: NodeTransport[] = [];
  let root = "";
  let agent: McpClient;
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
  type App = Awaited<ReturnType<typeof start>>;

  beforeAll(async () => {
    const fs = await nodeModule<{ mkdtemp(p: string): Promise<string>; mkdir(p: string): Promise<unknown>; realpath(p: string): Promise<string> }>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-never-`));
    await fs.mkdir(`${root}/media`);
    const made = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2", `${root}/media/tone.wav`], { encoding: "utf8" });
    if (made.status !== 0) throw new Error(`ffmpeg failed: ${made.stderr}`);
    agent = new McpClient(await spawn(), { clientName: "an agent" });
    await agent.initialize();
  });
  afterAll(() => procs.forEach((p) => p.kill()));

  const head = async (id: string) => (await agent.callTool<{ head_revision: number }>("project_status", { project: id })).head_revision;
  const add = (ids: string[], at: number[], media: string) => ids.map((id, i) => ({ op: "add_clip", id, media, stream: "audio", track: 0, start: String(at[i]), source_in: "0", duration: "1" }));
  const byAgent = async (id: string, ops: object[], label: string) => agent.callTool("edit_apply", { project: id, expected_revision: await head(id), batch_id: `${label}-${Math.random()}`, label, ops });
  const project = async (app: App, name: string) => {
    const { id } = await app.c.createProject({ name, folder: app.c.defaultFolder });
    const { imported } = await app.c.importPaths(id, [`${root}/media/tone.wav`]);
    await app.s().openProject(id);
    return { id, media: imported[0]! };
  };
  const present = (app: App) => new Set(app.s().project!.sequence.clips.map((c) => c.id));
  const mute = (app: App) => app.s().edit({ type: "track", trackId: "A1", patch: { muted: !app.s().project!.sequence.tracks.find((t) => t.id === "A1")!.muted } }, "Muted A1", "Mute A1");
  const put = (app: App, id: string, second: number, media: string) =>
    app.s().edit({ type: "insert", id, clip: { trackId: "A1", assetId: media, start: second * 30, sourceIn: 0, duration: 30 } }, `Added ${id}`, `Add ${id}`);

  /** The agent's sounds, undone with the project open. */
  const undone = async (name: string) => {
    const app = await start();
    const { id, media } = await project(app, name);
    await byAgent(id, add(Array.from({ length: MANY }, (_, i) => `s${i}`), Array.from({ length: MANY }, (_, i) => i), media.id), "sound");
    await app.s().openProject(id);
    await app.s().undo();
    expect(present(app).size).toBe(0);
    return { app, id, media: media.id };
  };

  it("brings the sounds back once what was put in their place is undone, as it says", async () => {
    const { app, media } = await undone("In the way");
    expect(await put(app, "music", 0, media)).toBe(true);
    expect(await put(app, "more", 200, media)).toBe(true);
    expect(await app.s().bringBack()).toBe(false);
    expect(app.s().toast?.text).toMatch(/^It doesn't fit with what you changed since\./);
    // One undo isn't enough: it says so again, and doesn't make that edit again.
    await app.s().undo();
    expect(await app.s().bringBack()).toBe(false);
    expect(present(app)).toEqual(new Set(["music"]));
    await app.s().undo();
    expect(await app.s().bringBack()).toBe(true);
    expect(app.s().toast?.text).toBe("Brought back \u201csound\u201d");
    expect(present(app).size).toBe(MANY);
    app.c.close();
  });

  it("brings back what fits of several steps, and says what doesn't", async () => {
    let app = await start();
    const { id, media } = await project(app, "One in the way");
    await byAgent(id, add(["c1"], [100], media.id), "older");
    app.s().goHome();
    await app.s().openProject(id);
    await byAgent(id, add(Array.from({ length: MANY }, (_, i) => `s${i}`), Array.from({ length: MANY }, (_, i) => i), media.id), "sound");
    await app.s().openProject(id);
    await app.s().edit({ type: "move", clipIds: ["c1"], delta: 30 }, "Moved c1", "Move c1");
    await app.s().undo();
    await app.s().undo();
    expect(present(app)).toEqual(new Set(["c1"]));
    await app.s().edit({ type: "delete", clipIds: ["c1"] }, "Deleted c1", "Delete c1");
    app.c.close();
    app = await start();
    await app.s().openProject(id);
    expect(await app.s().bringBack()).toBe(true);
    expect(present(app).size).toBe(MANY);
    expect(app.s().toast?.text).toBe("Brought back \u201csound\u201d. \u201cMove c1\u201d doesn't fit with what you changed since.");
    // Only that is left, and it is still there to be refused.
    expect(await app.s().bringBack()).toBe(false);
    expect(app.s().toast?.text).toMatch(/^It doesn't fit/);
    expect(present(app).size).toBe(MANY);
    app.c.close();
  });

  it("redoes at once in an app just started, before the history was read", async () => {
    const { app, id } = await undone("At once");
    await mute(app);
    app.c.close();
    const next = await start();
    next.c.readHistory = undefined as never;
    await next.s().openProject(id);
    expect(await next.s().redo()).toBe(true);
    expect(present(next).size).toBe(MANY);
    next.c.close();
  });

  it("isn't stopped by a setting that is as it was", async () => {
    const { app } = await undone("Muted twice");
    await mute(app);
    await app.s().undo();
    await mute(app);
    expect(app.s().canRedo).toBe(true);
    expect(await app.s().redo()).toBe(true);
    expect(present(app).size).toBe(MANY);
    app.c.close();
  });

  it(`holds in ${RUNS} random runs`, async () => {
    const one = Number(env("TOMADA_UNDO_SEED") ?? NaN);
    const seeds = Number.isNaN(one) ? Array.from({ length: RUNS }, (_, i) => i + 1) : [one];
    let app = await start();
    for (const seed of seeds) {
      const r = random(seed);
      const pick = (n: number) => Math.floor(r() * n);
      const { id, media } = await project(app, `Run ${seed}`);
      const log: string[] = [];
      const slot = new Map<string, number>();
      const deleted = new Set<string>();
      const where = () => `seed ${seed}: ${log.join(", ")}`;
      const reload = () => app.s().openProject(id);
      let n = 0;
      for (let step = 0; step < 20; step++) {
        const what = ["edit", "edit", "agent", "move", "move", "delete", "mute", "undo", "undo", "undo", "undo", "redo", "agent's undo", "home", "restart", "bring back"][pick(16)]!;
        log.push(what);
        if (what === "edit") {
          const at = pick(6);
          if (await put(app, `u${++n}`, at, media.id)) slot.set(`u${n}`, at);
        } else if (what === "agent") {
          const ats = [pick(3), 3 + pick(3)];
          const ids = [`a${++n}`, `a${++n}`];
          await byAgent(id, add(ids, ats, media.id), "agent").then(() => ids.forEach((x, i) => slot.set(x, ats[i]!)), () => {});
          await reload();
        } else if (what === "move" || what === "delete") {
          const there = [...present(app)];
          const x = there[pick(there.length)];
          if (!x) continue;
          log.push(x);
          if (what === "move") await app.s().edit({ type: "move", clipIds: [x], delta: 30 * (1 + pick(8)) }, `Moved ${x}`, `Move ${x}`);
          // Not undone, taken away on purpose.
          else if (await app.s().edit({ type: "delete", clipIds: [x] }, `Deleted ${x}`, `Delete ${x}`)) deleted.add(x);
        } else if (what === "mute") await mute(app);
        else if (what === "undo") await app.s().undo();
        else if (what === "redo") {
          const [offered, was] = [app.s().canRedo, await head(id)];
          const did = await app.s().redo();
          // Offered, it does something, or is offered no more.
          if (offered) expect(did ? (await head(id)) > was : !app.s().canRedo, where()).toBe(true);
        } else if (what === "agent's undo") {
          await agent.callTool("edit_undo", { project: id, expected_revision: await head(id) }).catch(() => {});
          await reload();
        } else if (what === "home") {
          app.s().goHome();
          await reload();
        } else if (what === "restart" && r() < 0.4) {
          app.c.close();
          app = await start();
          await reload();
        } else if (what === "bring back") await app.s().bringBack();
      }
      if (seed % 2) {
        app.c.close();
        app = await start();
        await reload();
      }
      // Everything ever added is there, or comes back.
      const seen = new Set(present(app));
      const missing = () => [...slot.keys()].filter((x) => !seen.has(x) && !deleted.has(x));
      let refusals = 0;
      for (let press = 0; missing().length && press < 60; press++) {
        const did = await app.s().bringBack();
        present(app).forEach((x) => seen.add(x));
        if (did) continue;
        const why = app.s().toast?.text ?? "";
        log.push(`refused: ${why}`);
        expect(why, where()).toMatch(/^It doesn't fit/);
        // As it says: undo it, or delete it.
        if (++refusals <= 2 && (await app.s().undo())) continue;
        // Where it lies now: it may have been moved there.
        const inTheWay = app.s().project!.sequence.clips.filter((c) => missing().some((m) => c.start < (slot.get(m)! + 1) * 30 && c.start + c.duration > slot.get(m)! * 30)).map((c) => c.id);
        if (inTheWay.length) await app.s().edit({ type: "delete", clipIds: inTheWay }, "Deleted", "Delete");
      }
      expect(missing(), where()).toEqual([]);
      app.s().goHome();
    }
    app.c.close();
  });
});
