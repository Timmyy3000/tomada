import type { Project } from "../../../domain/types";
import { insertOps } from "../../../features/timeline/editMath";
import type { ExportProgress } from "../../client";
import { EngineClient } from "../engineClient";
import { plainError } from "../errors";
import { McpClient } from "../mcp";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * An Editable project copy (project_export, 0.37.0) against the real engine (set TOMADA_MCP, see
 * engine.integration.test.ts), in an engine of its own as the app runs it. TOMADA_SMALL_DISK names a folder on a disk
 * with under 64 MB free, which the engine always leaves spare, for the refusal when there's no room; CI mounts one.
 */
const BIN = env("TOMADA_MCP");
const SMALL = env("TOMADA_SMALL_DISK");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string, o?: { recursive: boolean }): Promise<unknown>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  rename(a: string, b: string): Promise<void>;
  realpath(p: string): Promise<string>;
  readdir(p: string): Promise<string[]>;
  symlink(to: string, p: string): Promise<void>;
  appendFile(p: string, data: string): Promise<void>;
  access(p: string): Promise<void>;
}

describe.skipIf(!BIN)("an Editable project copy (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let fs: Fs;
  let tmp: string;
  const roots: string[] = [];
  const procs: NodeTransport[] = [];

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    tmp = (await nodeModule<{ tmpdir(): string }>("node:os")).tmpdir();
  });
  afterAll(async () => {
    for (const t of procs) t.kill();
    await Promise.all(procs.map((t) => t.exited));
    for (const r of roots) await fs.rm(r, { recursive: true, force: true });
  });

  const spawn = async (root: string) => {
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    return t;
  };
  const connect = async (root: string) => {
    const client = new EngineClient(await spawn(root), root, {
      mediaPresent: (p) => fs.access(p).then(() => true, () => false),
      exportEngine: async () => {
        const t = await spawn(root);
        return { ...t, close: () => t.kill() };
      },
    });
    await client.connect();
    return client;
  };
  /** A workspace with one project, "Cut", with clip.mp4's picture and sound on its timeline. */
  const setup = async ({ base = tmp, make = (file: string) => makeClip(file) }: { base?: string; make?: (file: string) => Promise<void> } = {}) => {
    const root = await fs.realpath(await fs.mkdtemp(`${base}/tomada-copy-`));
    roots.push(root);
    await fs.mkdir(`${root}/media`);
    await fs.mkdir(`${root}/exports`);
    await make(`${root}/media/clip.mp4`);
    const client = await connect(root);
    let project = await client.createProject({ name: "Cut", folder: root });
    expect((await client.importPaths(project.id, [`${root}/media/clip.mp4`])).rejected).toEqual([]);
    project = await client.openProject(project.id);
    await place(client, project, 0);
    return { root, client, project: await client.openProject(project.id), exports: () => fs.readdir(`${root}/exports`) };
  };
  const place = async (client: EngineClient, project: Project, at: number) => {
    const plan = insertOps(project.sequence, project.media[0]!, at, 0, 30, "V1");
    if (!plan.ok) throw new Error(plan.reason);
    return client.applyEdit(project.id, plan.op);
  };
  const failure = (p: Promise<unknown>) => p.then(() => Promise.reject(new Error("the copy was made")), (e: unknown) => e as Error & { code: string; originals?: unknown });

  it("copies the project with its history and originals; the copy opens in the app, undoes and edits on its own", async () => {
    const { root, client, project, exports } = await setup();
    const steps: ExportProgress[] = [];
    const r = await client.exportProject(project.id, "Hand off", { onProgress: (p) => steps.push(p) });
    expect(r.path).toBe(`${root}/exports/Hand off`);
    expect(r.leftOut).toBeUndefined();
    // The estimate is the originals; the copy adds the project file.
    expect(r.bytes).toBeGreaterThan(await client.projectCopySize(project.id));
    expect(await exports()).toEqual(["Hand off"]);
    expect((await fs.readdir(r.path)).sort()).toEqual(["Hand off.toma", "media"]);
    expect(steps.every((p, i) => i === 0 || p.percent >= steps[i - 1]!.percent)).toBe(true);
    expect(steps.at(-1)!.percent).toBe(100);
    expect(steps.map((p) => p.stage)).toContain("copying media");

    const id = "exports/Hand off/Hand off.toma";
    const copy = await client.openProject(id);
    expect(copy.sequence).toEqual(project.sequence);
    expect(copy.media.map((m) => [m.id, m.status])).toEqual(project.media.map((m) => [m.id, "ready"]));
    // It has its own originals: the first project's file can go.
    await fs.rename(`${root}/media/clip.mp4`, `${root}/clip-moved.mp4`);
    const other = await connect(root);
    expect((await other.openProject(id)).media.map((m) => m.status)).toEqual(["ready"]);
    const edited = await place(other, copy, 30);
    expect(edited.sequence.clips.length).toBeGreaterThan(copy.sequence.clips.length);
    // The app undoes the new edit, and stops at the copy as it was opened.
    await other.undo(id);
    expect(await other.undo(id)).toBeNull();
    expect((await other.openProject(id)).sequence.clips).toEqual(copy.sequence.clips);
    // The history came along: an agent's own undo goes on, back to before the clip was placed.
    const agent = new McpClient(await spawn(root));
    await agent.initialize();
    const { head_revision } = await agent.callTool<{ head_revision: number }>("project_status", { project: id });
    await agent.callTool("edit_undo", { project: id, expected_revision: head_revision });
    agent.close();
    expect((await other.openProject(id)).sequence.clips).toEqual([]);
    expect((await client.openProject(project.id)).sequence).toEqual(project.sequence);
  });

  /** Uncompressed noise, about 200 MB, so a copy is still going when the test acts. */
  const bigClip = async (file: string) => {
    const cp = await nodeModule<{ spawnSync(c: string, a: string[], o: object): { status: number | null; stderr: string } }>("node:child_process");
    const r = cp.spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "anoisesrc=r=48000:d=700", "-f", "lavfi", "-i", "color=black:s=64x64:r=30:d=700", "-map", "1:v", "-map", "0:a", "-c:v", "libx264", "-preset", "ultrafast", "-ac", "2", "-c:a", "pcm_s24le", "-f", "mov", file], { encoding: "utf8" });
    if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
  };

  it("lets edits go on while it copies, without them in the copy; Cancel leaves nothing", async () => {
    const { client, project, exports } = await setup({ make: bigClip });
    let copying!: () => void;
    const started = new Promise<void>((r) => (copying = r));
    let done = false;
    const running = client.exportProject(project.id, "Busy", { onProgress: (p) => p.stage === "copying media" && copying() }).finally(() => (done = true));
    await started;
    await place(client, project, 60);
    expect(done).toBe(false);
    await running;
    expect((await client.openProject("exports/Busy/Busy.toma")).sequence.clips).toEqual(project.sequence.clips);

    const abort = new AbortController();
    const e = await failure(client.exportProject(project.id, "Stopped", { signal: abort.signal, onProgress: (p) => p.stage === "copying media" && abort.abort() }));
    expect(e.code).toBe("cancelled");
    expect(await exports()).toEqual(["Busy"]);
    expect((await client.openProject(project.id)).sequence.clips.length).toBeGreaterThan(project.sequence.clips.length);
  });

  it("killed mid-copy leaves no folder under the copy's name, and the next copy there works and clears what it left", async () => {
    const { client, project, exports } = await setup({ make: bigClip });
    let killed = false;
    const e = await failure(
      client.exportProject(project.id, "Copy", {
        onProgress: (p) => {
          if (p.stage !== "copying media" || killed) return;
          killed = true;
          procs.at(-1)!.kill(); // the copy's own engine, the last one started
        },
      }),
    );
    expect(e.code).toBe("engine_exited");
    const left = await exports();
    expect(left).not.toContain("Copy");
    // It really was cut off while filling its hidden folder.
    expect(left.some((n) => n.startsWith(".Copy.") && n.endsWith(".copy.tmp"))).toBe(true);
    await client.exportProject(project.id, "Copy");
    expect(await exports()).toEqual(["Copy"]);
    expect((await client.openProject("exports/Copy/Copy.toma")).sequence).toEqual(project.sequence);
  });

  it("names a missing original and one that changed, as the originals the dialog shows", async () => {
    const { root, client, project, exports } = await setup();
    const clip = `${root}/media/clip.mp4`;
    await fs.rename(clip, `${root}/away.mp4`);
    const missing = await failure(client.exportProject(project.id, "Copy"));
    expect(missing).toMatchObject({ code: "not_found", originals: [{ assetId: project.media[0]!.id, changed: false }] });
    await fs.rename(`${root}/away.mp4`, clip);
    await fs.appendFile(clip, "more");
    const changed = await failure(client.exportProject(project.id, "Copy"));
    expect(changed).toMatchObject({ code: "not_found", originals: [{ assetId: project.media[0]!.id, changed: true }] });
    expect(await exports()).toEqual([]);
  });

  it("makes the copy without a missing original nothing uses, and says which", async () => {
    const { root, client, project } = await setup();
    await makeClip(`${root}/media/spare.mp4`, 1);
    expect((await client.importPaths(project.id, [`${root}/media/spare.mp4`])).rejected).toEqual([]);
    await fs.rm(`${root}/media/spare.mp4`, { recursive: false, force: true });
    expect((await client.exportProject(project.id, "Copy")).leftOut).toEqual(["spare.mp4"]);
  });

  it("refuses a folder that exists, one Windows can't have, no exports folder, and exports leading outside, in plain words", async () => {
    const { root, client, project, exports } = await setup();
    const say = async (name: string) => plainError(await failure(client.exportProject(project.id, name))).text;
    await fs.mkdir(`${root}/exports/Copy`);
    expect(await say("Copy")).toBe("There's already something called Copy there. Choose another folder name.");
    expect(await say("CON")).toBe("Windows can't have a folder called CON. Try _CON.");
    expect(await exports()).toEqual(["Copy"]);
    await fs.rm(`${root}/exports`, { recursive: true, force: true });
    expect(await say("Copy")).toBe("The exports folder doesn't exist in the workspace.");
    const outside = await fs.realpath(await fs.mkdtemp(`${tmp}/tomada-outside-`));
    roots.push(outside);
    await fs.symlink(outside, `${root}/exports`);
    expect(await say("Copy")).toBe("The exports folder leads outside the workspace, so the copy can't go there.");
    expect(await fs.readdir(outside)).toEqual([]);
  });

  it.skipIf(!SMALL)("refuses when the disk hasn't the room, and leaves nothing (TOMADA_SMALL_DISK)", async () => {
    const { client, project, exports } = await setup({ base: SMALL! });
    const e = await failure(client.exportProject(project.id, "Copy"));
    expect(e.code).toBe("no_space");
    expect(plainError(e).text).toMatch(/^There isn't enough free space\. It needs \d+ MB and the disk has \d+ MB\.$/);
    expect(await exports()).toEqual([]);
  });
});
