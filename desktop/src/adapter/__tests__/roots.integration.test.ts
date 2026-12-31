import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type { TomadaClient } from "../client";
import { DesktopEngineClient } from "../desktop";
import { env, makeClip, nodeModule, spawnEngine, type NodeTransport } from "../engine/__tests__/nodeTransport";
import type { Host } from "../host/host";
import { joinNative } from "../host/paths";
import { withProjectsAnywhere } from "../projects";

/*
 * Projects in a folder inside the workspace, against the real engine (set TOMADA_MCP, see
 * engine.integration.test.ts): the media each has must still be found after the app starts again.
 */
const BIN = env("TOMADA_MCP");
interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string, o: { recursive: boolean }): Promise<unknown>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
  copyFile(a: string, b: string): Promise<void>;
  access(p: string): Promise<void>;
  stat(p: string): Promise<{ size: number }>;
  cp(a: string, b: string, o: { recursive: boolean }): Promise<void>;
  appendFile(p: string, data: string): Promise<void>;
  rename(a: string, b: string): Promise<void>;
  readdir(p: string): Promise<string[]>;
}

describe.skipIf(!BIN)("a project in a folder inside the workspace (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let fs: Fs;
  let work: string;
  let clip: string;
  let procs: NodeTransport[] = [];
  const exists = (p: string) => fs.access(p).then(() => true, () => false);
  const onDisk = (p: string) => fs.stat(p).then((f) => f.size, () => false as const);

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    const tmp = (await nodeModule<{ tmpdir(): string }>("node:os")).tmpdir();
    work = await fs.realpath(await fs.mkdtemp(joinNative(tmp, "tomada-roots-")));
    clip = joinNative(work, "outside.mp4");
    await makeClip(clip);
  });
  const quit = async () => {
    for (const t of procs) t.kill();
    await Promise.all(procs.map((t) => t.exited));
    procs = [];
  };
  afterAll(async () => {
    await quit();
    await fs.rm(work, { recursive: true, force: true });
  });

  /** A client of one folder, by itself. */
  const alone = async (folder: string) => {
    const os = {
      fileUrl: (p: string) => p,
      fileOnDisk: onDisk,
      outsideMedia: async () => [],
      reportProjects: async () => {},
      resolveInWorkspace: (r: string, rel: string) => joinNative(r, rel),
      prepareExport: async (r: string, dir: string, name: string) => (await fs.mkdir(joinNative(r, dir), { recursive: true }), `${dir}/${name}`),
      ensureInWorkspace: async (r: string, from: string) => {
        const name = from.split(/[\\/]/).pop()!;
        await fs.mkdir(joinNative(r, "media"), { recursive: true });
        await fs.copyFile(from, joinNative(r, "media", name));
        return `media/${name}`;
      },
    } as unknown as Host;
    const transport = await spawnEngine(BIN!, folder);
    procs.push(transport);
    const client = new DesktopEngineClient(transport, folder, os);
    await client.connect();
    return { client };
  };

  /** The app, started: `newFolder` is where new projects go; `noted` is what the native side keeps between runs. */
  const start = async (newFolder: string | null, noted: Map<string, boolean>): Promise<TomadaClient> => {
    await quit();
    const root = joinNative(work, "Tomada");
    const os = {
      fileUrl: (p: string) => p,
      fileOnDisk: onDisk,
      outsideMedia: async () => [],
      reportProjects: async () => {},
      listProjects: async () => [],
      resolveInWorkspace: (r: string, rel: string) => joinNative(r, rel),
      // As host.ts copies an import in: into media/ of the folder the client was started for.
      ensureInWorkspace: async (r: string, from: string) => {
        await fs.mkdir(joinNative(r, "media"), { recursive: true });
        const name = from.split(/[\\/]/).pop()!;
        await fs.copyFile(from, joinNative(r, "media", name === "outside.mp4" ? "a.mp4" : name));
        return `media/${name === "outside.mp4" ? "a.mp4" : name}`;
      },
    } as unknown as Host;
    const client = async (folder: string) => {
      const t = await spawnEngine(BIN!, folder);
      procs.push(t);
      const c = new DesktopEngineClient(t, folder, os);
      await c.connect();
      return c;
    };
    const host = {
      openChosenProject: async (p: string) => p,
      lookAtChosenProject: async (p: string) => p,
      projectFiles: async (paths: string[]) => paths.map(() => null),
      recentProjects: async () => [],
      forgetProject: async () => {},
      restoreProject: async () => {},
      projectRooted: async (p: string) => noted.get(p) ?? null,
      rootProject: async (p: string, own: boolean, made = false) => void ((made || !noted.has(p)) && noted.set(p, own)),
      newProjectsFolder: async () => newFolder,
      pickNewProjectsFolder: async () => newFolder,
      resetNewProjectsFolder: async () => {},
      pickProjectFolder: async () => null,
      useForNewProjects: async () => {},
      folderProblem: async () => null,
    };
    return withProjectsAnywhere(await client(root), root, client, host, newFolder);
  };
  /** The project as an engine before contract 0.57.0 left it: media named `name` (or all) stored from the root, which was its folder, without `./`. */
  const asBefore = async (project: string, name = "") => {
    await quit();
    const { execFileSync } = await nodeModule<{ execFileSync(cmd: string, args: string[]): unknown }>("node:child_process");
    const change = "UPDATE media SET info = json_set(info, '$.path', substr(json_extract(info, '$.path'), 3)) WHERE json_extract(info, '$.path') LIKE './%' || ?";
    execFileSync("python3", ["-c", "import sqlite3, sys\nc = sqlite3.connect(sys.argv[1])\nn = c.execute(sys.argv[2], [sys.argv[3]]).rowcount\nc.commit()\nsys.exit(n < 1)", project, change, name]);
  };
  const status = async (c: TomadaClient, id: string) => (await c.openProject(id)).media.map((m) => m.status);

  it("made there, with media beside it, is found from there after a restart, wherever new projects go then", async () => {
    const folder = joinNative(work, "Tomada", "Clients");
    await fs.mkdir(folder, { recursive: true });
    for (const name of ["noted", "older", "beside"]) {
      const noted = new Map<string, boolean>();
      let app = await start(folder, noted);
      const { id } = await app.createProject({ name, folder });
      expect((await app.importDroppedPaths!(id, [clip])).imported).toHaveLength(1);
      expect(await exists(joinNative(folder, "media", "a.mp4"))).toBe(true);
      if (name !== "noted") noted.clear();
      // "older": made before this was noted, so it is known by where its media is.
      if (name === "older") await asBefore(id);
      app = await start(null, noted);
      expect(await status(app, app.projectAt!(id)!)).toEqual(["ready"]);
      // "beside": stored from the project's folder, its media is found from any root, and there is nothing to guess or note.
      expect(noted.get(id)).toBe(name === "beside" ? undefined : true);
    }
  });

  it("opened by the workspace's engine keeps its media in the workspace, also once its folder is where new projects go", async () => {
    const folder = joinNative(work, "Tomada", "Old");
    await fs.mkdir(folder, { recursive: true });
    // As one copied there, or made by an agent: nothing in it yet.
    const maker = await spawnEngine(BIN!, joinNative(work, "Tomada"));
    const bare = new DesktopEngineClient(maker, joinNative(work, "Tomada"), { fileUrl: (p: string) => p, fileOnDisk: onDisk, reportProjects: async () => {} } as unknown as Host);
    procs.push(maker);
    await bare.connect();
    await bare.createProject({ name: "old", folder });
    const path = joinNative(folder, "old.toma");

    const noted = new Map<string, boolean>();
    let app = await start(null, noted);
    const { id } = await app.openProject(app.projectAt!(path)!);
    expect(id).toBe("Old/old.toma");
    expect((await app.importDroppedPaths!(id, [clip])).imported).toHaveLength(1);
    expect(await exists(joinNative(work, "Tomada", "media", "a.mp4"))).toBe(true);
    for (const newFolder of [folder, null]) {
      app = await start(newFolder, noted);
      for (const at of [path, id]) expect(await status(app, at)).toEqual(["ready"]);
      // The workspace finds all of it, so there is nothing to guess or note.
      expect(noted.size).toBe(0);
    }
  });

  it("an editable copy with a newer import, brought into the workspace, has all its media", async () => {
    // Made and added to outside the workspace, by an engine of its own folder, as the app would.
    const far = joinNative(work, "Elsewhere");
    await fs.mkdir(joinNative(far, "media"), { recursive: true });
    const { client: maker } = await alone(far);
    const { id } = await maker.createProject({ name: "film", folder: "" });
    const take = async (n: number) => {
      const file = joinNative(work, `take${n}.mp4`);
      await fs.copyFile(clip, file);
      // Other bytes at the end: a file of its own, which still plays.
      await fs.appendFile(file, "x".repeat(n));
      return file;
    };
    expect((await maker.importDroppedPaths(id, [await take(1), await take(2)])).imported).toHaveLength(2);
    const media = (await maker.openProject(id)).media;
    await maker.applyEdit(id, { type: "batch", ops: media.map((m, i) => ({ type: "insert" as const, id: `c${i}`, clip: { trackId: "V1", assetId: m.id, start: i * 30, sourceIn: 0, duration: 15 } })) }, "Add");
    await maker.exportProject(id, "copy");
    const copy = joinNative(far, "exports", "copy");
    const { client: own } = await alone(copy);
    const file = (await fs.readdir(copy)).find((f) => f.endsWith(".toma"))!;
    await own.openProject(file);
    expect((await own.importDroppedPaths(file, [await take(3)])).imported).toHaveLength(1);
    await quit();
    await fs.cp(copy, joinNative(work, "Tomada", "copy"), { recursive: true });

    const noted = new Map<string, boolean>();
    for (const older of [false, true]) {
      // An older engine stored the newer import from its root, and only the copied ones from the project's folder.
      if (older) await asBefore(joinNative(work, "Tomada", "copy", file), "take3.mp4");
      const app = await start(null, noted);
      const opened = await app.openProject(`copy/${file}`);
      expect(opened.media.map((m) => m.status)).toEqual(["ready", "ready", "ready"]);
      expect([...noted.values()]).toEqual(older ? [true] : []);
    }
  });

  it.each([["Camera", false], ["Older camera", true]] as const)("another file with the same name isn't the project's: %s", async (name, older) => {
    const folder = joinNative(work, "Tomada", name);
    await fs.mkdir(folder, { recursive: true });
    const noted = new Map<string, boolean>();
    let app = await start(folder, noted);
    const { id } = await app.createProject({ name: "shoot", folder });
    const shot = joinNative(work, "C0001.mp4");
    await fs.copyFile(clip, shot);
    await fs.appendFile(shot, "one");
    expect((await app.importDroppedPaths!(id, [shot])).imported).toHaveLength(1);
    // From before roots were noted, and the workspace has a C0001.mp4 of its own.
    noted.clear();
    if (older) await asBefore(id);
    await fs.appendFile(shot, "another day");
    await fs.mkdir(joinNative(work, "Tomada", "media"), { recursive: true });
    await fs.copyFile(shot, joinNative(work, "Tomada", "media", "C0001.mp4"));
    app = await start(null, noted);
    expect(await status(app, `${name}/shoot.toma`)).toEqual(["ready"]);
    expect([...noted.values()]).toEqual(older ? [true] : []);
    // With its own file gone, the other one still isn't taken for it.
    await fs.rename(joinNative(folder, "media", "C0001.mp4"), joinNative(folder, "kept.mp4"));
    await fs.copyFile(shot, joinNative(folder, "media", "C0001.mp4"));
    app = await start(null, noted);
    const [m] = (await app.openProject(`${name}/shoot.toma`)).media;
    expect(m).toMatchObject({ status: "missing" });
    expect(m!.statusDetail).toContain("another one with the same name");
  });
});
