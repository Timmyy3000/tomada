import type { Project } from "../../../domain/types";
import { insertOps } from "../../../features/timeline/editMath";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { isRenderScrap } from "../paths";
import type { EngineStatus } from "../wire";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Export in an engine of its own, against the real engine (set TOMADA_MCP, see engine.integration.test.ts):
 * edits go on while it renders, the file is the revision shown when Export was pressed, and Cancel leaves nothing.
 */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string, o?: { recursive: boolean }): Promise<unknown>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
  readdir(p: string): Promise<string[]>;
  readFile(p: string): Promise<Uint8Array>;
}

describe.skipIf(!BIN)("export in a second engine (TOMADA_MCP)", { timeout: 240_000 }, () => {
  let fs: Fs;
  let sha256: (bytes: Uint8Array) => string;
  let root: string;
  const procs: NodeTransport[] = [];
  let a: EngineClient;
  let project: Project;

  const exportsDir = () => `${root}/exports`;
  const scraps = async (name: string) => (await fs.readdir(exportsDir())).filter((e) => isRenderScrap(e, name));
  const head = async () => {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const mcp = new McpClient(t);
    await mcp.initialize();
    return { mcp, status: () => mcp.callTool<EngineStatus>("project_status", { project: project.id, detail: "full" }) };
  };

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    const crypto = await nodeModule<{ createHash(a: string): { update(b: Uint8Array): { digest(e: string): string } } }>("node:crypto");
    sha256 = (b) => crypto.createHash("sha256").update(b).digest("hex");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-export-`));
    await fs.mkdir(`${root}/media`);
    await fs.mkdir(exportsDir());
    // Long enough that an export is still rendering while an edit lands.
    await makeClip(`${root}/media/long.mp4`, 20);
    const main = await spawnEngine(BIN!, root);
    procs.push(main);
    a = new EngineClient(main, root, {
      // The node transport's close ends stdin, which a rendering engine doesn't read: stop it as the desktop host does.
      exportEngine: async () => {
        const t = await spawnEngine(BIN!, root);
        procs.push(t);
        return { ...t, close: () => t.kill() };
      },
      removeExportScraps: async (output) => {
        const name = output.slice(output.lastIndexOf("/") + 1);
        for (const e of await scraps(name)) await fs.rm(`${exportsDir()}/${e}`, { recursive: false, force: true });
      },
    });
    await a.connect();
    project = await a.createProject({ name: "Export", folder: root });
    expect((await a.importPaths(project.id, [`${root}/media/long.mp4`])).rejected).toEqual([]);
    project = await a.openProject(project.id);
    const m = project.media[0]!;
    const plan = insertOps(project.sequence, m, 0, 0, m.duration, "V1");
    if (!plan.ok) throw new Error("planning failed");
    await a.applyEdit(project.id, plan.op);
    project = await a.openProject(project.id);
  }, 120_000);

  afterAll(async () => {
    for (const t of procs) t.kill();
    await Promise.all(procs.map((t) => t.exited));
    if (root) await fs.rm(root, { recursive: true, force: true });
  });

  it("keeps answering edits while it renders, and the file is the revision shown when Export was pressed", async () => {
    const other = await head();
    const pinned = (await other.status()).head_revision;
    let rendered = false;
    const progress: { percent: number; stage: string }[] = [];
    const running = a.exportVideo(project.id, { output: "exports/background.mp4", onProgress: (p) => progress.push(p) }).finally(() => (rendered = true));
    // An edit through the app's own engine, while the export renders: it lands before the render ends.
    const m = project.media[0]!;
    const plan = insertOps(project.sequence, m, project.sequence.clips.reduce((e, c) => Math.max(e, c.start + c.duration), 0), 0, 30, "V1");
    if (!plan.ok) throw new Error("planning failed");
    await a.applyEdit(project.id, plan.op);
    expect(rendered).toBe(false);
    expect((await other.status()).head_revision).toBeGreaterThan(pinned);
    const r = await running;
    expect(r.frames).toBe(20 * 30);
    // Contract 0.20.0 progress: it only goes up, names what it's doing, and ends at 100.
    expect(progress.length).toBeGreaterThan(2);
    expect(progress.every((p, i) => i === 0 || p.percent >= progress[i - 1]!.percent)).toBe(true);
    expect(progress.at(-1)!.percent).toBe(100);
    expect(progress.map((p) => p.stage)).toContain("drawing frames");
    // The same revision rendered on its own, with nothing editing meanwhile: the same bytes.
    await other.mcp.callTool("render_range", { project: project.id, output: "exports/clean.mp4", revision: pinned, overwrite: false }, 600_000);
    expect(sha256(await fs.readFile(`${exportsDir()}/background.mp4`))).toBe(sha256(await fs.readFile(`${exportsDir()}/clean.mp4`)));
    expect(await scraps("background.mp4")).toEqual([]);
  });

  it("asks the engine for the quality chosen: the better, the bigger", async () => {
    const sizes: number[] = [];
    for (const quality of ["draft", "standard", "high"] as const) {
      await a.exportVideo(project.id, { output: `exports/${quality}.mp4`, quality });
      sizes.push((await fs.readFile(`${exportsDir()}/${quality}.mp4`)).length);
    }
    expect(sizes).toEqual([...sizes].sort((x, y) => x - y));
    expect(new Set(sizes).size).toBe(3);
  });

  it("offers a fast export where the graphics card can, and says whether it made the file", async () => {
    const works = await a.canExportFast(project.id);
    const fast = await a.exportVideo(project.id, { output: "exports/fast.mp4", quality: "standard", fast: true });
    expect(fast.fast).toBe(works);
    expect(fast.warnings.filter((w) => w.startsWith("fast: "))).toHaveLength(works ? 0 : 1);
    // Without a card that can, it is the file it always was.
    if (!works) expect(sha256(await fs.readFile(`${exportsDir()}/fast.mp4`))).toBe(sha256(await fs.readFile(`${exportsDir()}/standard.mp4`)));
  });

  it("refuses to start when an original is missing, and names it", async () => {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const withCheck = new EngineClient(t, root, { mediaPresent: async (p) => !p.endsWith("long.mp4") });
    await withCheck.connect();
    await withCheck.openProject(project.id);
    await expect(withCheck.exportVideo(project.id, { output: "exports/missing.mp4" })).rejects.toMatchObject({ code: "media", message: expect.stringMatching(/^long\.mp4 is missing, so it can’t be exported\. Put it back at .*long\.mp4/) });
    expect((await fs.readdir(exportsDir())).filter((e) => e.includes("missing.mp4"))).toEqual([]);
  });

  it("Cancel stops the export engine and leaves no file, whole or partial; edits go on", async () => {
    const abort = new AbortController();
    const running = a.exportVideo(project.id, { output: "exports/cancelled.mp4", signal: abort.signal });
    // Cancel once it is writing its temporary file.
    for (let i = 0; i < 600 && (await scraps("cancelled.mp4")).length === 0; i++) await new Promise((r) => setTimeout(r, 50));
    expect((await scraps("cancelled.mp4")).length).toBeGreaterThan(0);
    abort.abort();
    await expect(running).rejects.toMatchObject({ code: "cancelled" });
    const left = await fs.readdir(exportsDir());
    expect(left.filter((e) => e === "cancelled.mp4" || isRenderScrap(e, "cancelled.mp4"))).toEqual([]);
    project = await a.openProject(project.id);
    expect(project.sequence.clips.length).toBeGreaterThan(0);
  });

  /** A client of its own on this workspace, its export engines wrapped by `wrap`, with the project open. */
  const exporter = async (cancelGraceMs: number, wrap: (t: NodeTransport) => NodeTransport = (t) => t) => {
    const main = await spawnEngine(BIN!, root);
    procs.push(main);
    const apart: NodeTransport[] = [];
    const c = new EngineClient(main, root, {
      cancelGraceMs,
      exportEngine: async () => {
        const t = await spawnEngine(BIN!, root);
        procs.push(t);
        apart.push(t);
        return wrap({ ...t, close: () => t.kill() });
      },
      removeExportScraps: async (output) => {
        const name = output.slice(output.lastIndexOf("/") + 1);
        for (const e of await scraps(name)) await fs.rm(`${exportsDir()}/${e}`, { recursive: false, force: true });
      },
    });
    await c.connect();
    await c.openProject(project.id);
    return { c, apart };
  };
  const writing = async (name: string) => {
    for (let i = 0; i < 600 && (await scraps(name)).length === 0; i++) await new Promise((r) => setTimeout(r, 50));
    expect((await scraps(name)).length).toBeGreaterThan(0);
  };

  it("Cancel asks the export engine to stop, and it does by itself: no file, and its process ends", async () => {
    // A grace far past the test's own timeout: only the engine's own cancelled reply can end this export in time.
    const { c, apart } = await exporter(10 * 60_000);
    const abort = new AbortController();
    const running = c.exportVideo(project.id, { output: "exports/asked.mp4", signal: abort.signal });
    await writing("asked.mp4");
    const t0 = Date.now();
    abort.abort();
    await expect(running).rejects.toMatchObject({ code: "cancelled" });
    expect(Date.now() - t0).toBeLessThan(5_000);
    await apart[0]!.exited;
    expect((await fs.readdir(exportsDir())).filter((e) => e === "asked.mp4" || isRenderScrap(e, "asked.mp4"))).toEqual([]);
    c.close();
  });

  it("an export engine that doesn't answer Cancel is stopped by force after the grace, leaving nothing", async () => {
    // Its Cancel never arrives: the engine renders on, as one that had hung would.
    const deaf = (t: NodeTransport): NodeTransport => ({ ...t, send: (line: string) => (line.includes("notifications/cancelled") ? undefined : t.send(line)) });
    const { c, apart } = await exporter(300, deaf);
    const abort = new AbortController();
    const running = c.exportVideo(project.id, { output: "exports/deaf.mp4", signal: abort.signal });
    await writing("deaf.mp4");
    abort.abort();
    await expect(running).rejects.toMatchObject({ code: "cancelled" });
    await apart[0]!.exited;
    expect((await fs.readdir(exportsDir())).filter((e) => e === "deaf.mp4" || isRenderScrap(e, "deaf.mp4"))).toEqual([]);
    c.close();
  });

  /** An edit from another client, then undone; resolves once it is in. */
  const editElsewhere = async () => {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const b = new EngineClient(t, root);
    await b.connect();
    const theirs = await b.openProject(project.id);
    const m = theirs.media[0]!;
    const plan = insertOps(theirs.sequence, m, theirs.sequence.clips.reduce((e, c) => Math.max(e, c.start + c.duration), 0), 0, 30, "V1");
    if (!plan.ok) throw new Error("planning failed");
    await b.applyEdit(project.id, plan.op);
    return async () => {
      await b.undo(project.id);
      b.close();
    };
  };
  const until = async (ok: () => boolean) => {
    for (let i = 0; i < 200 && !ok(); i++) await new Promise((r) => setTimeout(r, 25));
  };

  it("an export engine that stops mid-render isn't the app's engine stopping: live refresh stays on", async () => {
    const stopped = vi.fn();
    const off = a.onEngineExit(stopped);
    const changed = vi.fn();
    const ended = vi.fn();
    const unwatch = a.watchChanges(project.id, changed, ended);
    try {
      const running = a.exportVideo(project.id, { output: "exports/killed.mp4" });
      for (let i = 0; i < 600 && (await scraps("killed.mp4")).length === 0; i++) await new Promise((r) => setTimeout(r, 50));
      procs.at(-1)!.kill();
      await expect(running).rejects.toMatchObject({ code: "engine_exited" });
      const undo = await editElsewhere();
      await until(() => changed.mock.calls.length > 0);
      expect(changed).toHaveBeenCalled();
      expect(ended).not.toHaveBeenCalled();
      expect(stopped).not.toHaveBeenCalled();
      await undo();
    } finally {
      unwatch();
      off();
    }
  });

  // Last: it replaces the app's engine for the rest of the file.
  it("after Restart engine, the reopened project is watched by push again, not polled", async () => {
    await a.restartEngine!();
    project = await a.openProject(project.id);
    const changed = vi.fn();
    const ended = vi.fn();
    const unwatch = a.watchChanges(project.id, changed, ended);
    try {
      const undo = await editElsewhere();
      await until(() => changed.mock.calls.length > 0);
      expect(changed).toHaveBeenCalled();
      expect(ended).not.toHaveBeenCalled();
      await undo();
    } finally {
      unwatch();
    }
  });
});
