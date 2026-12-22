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
}

describe.skipIf(!BIN)("a project in a folder inside the workspace (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let fs: Fs;
  let work: string;
  let clip: string;
  let procs: NodeTransport[] = [];
  const exists = (p: string) => fs.access(p).then(() => true, () => false);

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

  /** The app, started: `newFolder` is where new projects go; `noted` is what the native side keeps between runs. */
  const start = async (newFolder: string | null, noted: Map<string, boolean>): Promise<TomadaClient> => {
    await quit();
    const root = joinNative(work, "Tomada");
    const os = {
      fileUrl: (p: string) => p,
      fileExists: exists,
      outsideMedia: async () => [],
      reportProjects: async () => {},
      listProjects: async () => [],
      resolveInWorkspace: (r: string, rel: string) => joinNative(r, rel),
      // As host.ts copies an import in: into media/ of the folder the client was started for.
      ensureInWorkspace: async (r: string, from: string) => {
        await fs.mkdir(joinNative(r, "media"), { recursive: true });
        await fs.copyFile(from, joinNative(r, "media", "a.mp4"));
        return "media/a.mp4";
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
      recentProjects: async () => [],
      forgetProject: async () => {},
      restoreProject: async () => {},
      projectRooted: async (p: string) => noted.get(p) ?? null,
      rootProject: async (p: string, own: boolean) => void noted.set(p, own),
      newProjectsFolder: async () => newFolder,
      pickNewProjectsFolder: async () => newFolder,
      resetNewProjectsFolder: async () => {},
    };
    return withProjectsAnywhere(await client(root), root, client, host, newFolder);
  };
  const status = async (c: TomadaClient, id: string) => (await c.openProject(id)).media.map((m) => m.status);

  it("made there, with media beside it, is found from there after a restart, wherever new projects go then", async () => {
    const folder = joinNative(work, "Tomada", "Clients");
    await fs.mkdir(folder, { recursive: true });
    for (const keepsNotes of [true, false]) {
      const noted = new Map<string, boolean>();
      let app = await start(folder, noted);
      const name = keepsNotes ? "noted" : "older";
      const { id } = await app.createProject({ name, folder });
      expect((await app.importDroppedPaths!(id, [clip])).imported).toHaveLength(1);
      expect(await exists(joinNative(folder, "media", "a.mp4"))).toBe(true);
      // "older": made before this was noted, so it is known by where its media is.
      if (!keepsNotes) noted.clear();
      app = await start(null, noted);
      expect(await status(app, app.projectAt!(id)!)).toEqual(["ready"]);
      expect(noted.get(id)).toBe(true);
    }
  });

  it("opened by the workspace's engine keeps its media in the workspace, also once its folder is where new projects go", async () => {
    const folder = joinNative(work, "Tomada", "Old");
    await fs.mkdir(folder, { recursive: true });
    // As one copied there, or made by an agent: nothing in it yet.
    const maker = await spawnEngine(BIN!, joinNative(work, "Tomada"));
    const bare = new DesktopEngineClient(maker, joinNative(work, "Tomada"), { fileUrl: (p: string) => p, fileExists: exists, reportProjects: async () => {} } as unknown as Host);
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
      expect(noted.get(path)).toBe(false);
    }
  });
});
