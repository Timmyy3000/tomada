import { describe, expect, it, vi } from "vitest";
import type { Project } from "../../domain/types";
import type { TomadaClient } from "../client";
import type { DesktopEngineClient } from "../desktop";
import { isElsewhere, withProjectsAnywhere, type ProjectsHost } from "../projects";

const WORK = "C:\\Users\\ana\\Documents\\Tomada";

/** A client of one folder: records its calls, and answers with projects named by their file. */
function fake(folder: string) {
  const calls: [string, ...unknown[]][] = [];
  const exits = new Set<() => void>();
  const project = (id: string) => ({ id, name: id, path: `${folder}\\${id}`, sequence: { fps: 30, clips: [{ start: 0, duration: 90 }] }, media: [] }) as unknown as Project;
  const say = <T>(name: string, answer: (...a: never[]) => T) => (...a: unknown[]) => (calls.push([name, ...a]), answer(...(a as never[])));
  const client = {
    mode: "engine",
    folder,
    defaultFolder: folder,
    projectAt: (p: string) => (p.toLowerCase().startsWith(`${WORK.toLowerCase()}\\`) ? p.slice(WORK.length + 1).replace(/\\/g, "/") : null),
    openProject: say("openProject", async (id: string) => project(id)),
    createProject: say("createProject", async (i: { name: string }) => project(`${i.name}.toma`)),
    listRecents: async () => [{ id: "here.toma", name: "here", path: `${WORK}\\here.toma`, openedAt: 5 }],
    removeRecent: say("removeRecent", async () => {}),
    applyEdit: say("applyEdit", async () => "edited"),
    exportVideo: say("exportVideo", () => new Promise(() => {})),
    enginePicture: say("enginePicture", (id: string) => `${folder}|${id}`),
    showing: say("showing", () => {}),
    stopAgent: say("stopAgent", () => {}),
    onEngineExit: (cb: () => void) => (exits.add(cb), () => exits.delete(cb)),
    revealPath: say("revealPath", async () => {}),
    restartEngine: async () => void calls.push(["restartEngine"]),
    close: say("close", () => {}),
  };
  return { client: client as unknown as DesktopEngineClient, calls, exit: () => exits.forEach((cb) => cb()) };
}

function setup(over: Partial<ProjectsHost> = {}, newFolder: string | null = null) {
  const base = fake(WORK);
  const opened = new Map<string, ReturnType<typeof fake>>();
  const open = vi.fn(async (folder: string) => {
    const f = fake(folder);
    opened.set(folder, f);
    return f.client;
  });
  const host: ProjectsHost = {
    openChosenProject: vi.fn(async (p: string) => p),
    recentProjects: async () => [],
    forgetProject: vi.fn(async () => {}),
    restoreProject: vi.fn(async () => {}),
    newProjectsFolder: vi.fn(async () => null),
    pickNewProjectsFolder: async () => "E:\\films",
    resetNewProjectsFolder: async () => {},
    ...over,
  };
  return { base, opened, open, host, client: withProjectsAnywhere(base.client, WORK, open, host, newFolder) as TomadaClient & { close(): void } };
}

describe("projects anywhere", () => {
  it("knows a project elsewhere by its full path", () => {
    expect(["D:\\a\\cut.toma", "\\\\server\\share\\a\\cut.toma", "/home/a/cut.TOMA"].every(isElsewhere)).toBe(true);
    expect(["cut.toma", "sub/cut.toma", "D:\\a\\cut.mp4", "chat-1", null].some(isElsewhere)).toBe(false);
  });

  it("leaves the workspace's projects as they were", async () => {
    const { client, base, open } = setup();
    expect((await client.openProject("cut.toma")).id).toBe("cut.toma");
    expect(client.projectAt!(`${WORK}\\sub\\cut.toma`)).toBe("sub/cut.toma");
    await client.applyEdit("cut.toma", { type: "x" } as never, "l");
    expect(base.calls.map((c) => c.slice(0, 2))).toEqual([["openProject", "cut.toma"], ["applyEdit", "cut.toma"]]);
    expect(open).not.toHaveBeenCalled();
  });

  it("opens one elsewhere in an engine of its own folder, and sends its calls there", async () => {
    const { client, base, opened, host } = setup();
    const id = client.projectAt!("D:\\films\\a\\cut.toma")!;
    expect((await client.openProject(id)).id).toBe(id);
    expect(host.openChosenProject).toHaveBeenCalledWith(id);
    client.showing!(id);
    await client.applyEdit(id, { type: "x" } as never, "l");
    expect(client.enginePicture!(id)).toBe("D:\\films\\a|cut.toma");
    expect(opened.get("D:\\films\\a")!.calls.map((c) => c.slice(0, 2))).toEqual([["openProject", "cut.toma"], ["showing", "cut.toma"], ["applyEdit", "cut.toma"], ["enginePicture", "cut.toma"]]);
    expect(base.calls).toEqual([["showing", null]]);
    // A refresh of the project shown isn't the user opening it again.
    await client.openProject(id);
    expect(host.openChosenProject).toHaveBeenCalledTimes(1);
  });

  it("opens nothing the native side refuses", async () => {
    const { client, open } = setup({ openChosenProject: async () => Promise.reject(new Error("Choose cut.toma with Open project first.")) });
    await expect(client.openProject("D:\\films\\cut.toma")).rejects.toThrow("Choose cut.toma");
    expect(open).not.toHaveBeenCalled();
  });

  it("lists both kinds newest first, one that is away included; removing and undoing go to the native list", async () => {
    const { client, host } = setup({ recentProjects: async () => [{ path: "E:\\usb\\old.toma", opened: 9, present: false }, { path: `${WORK}\\here.toma`, opened: 8, present: true }] });
    const list = await client.listRecents();
    expect(list.map((r) => [r.id, r.missing ?? false])).toEqual([["E:\\usb\\old.toma", true], ["here.toma", false]]);
    await client.removeRecent(list[0]!.id);
    await client.restoreRecent(list[0]!);
    expect(host.forgetProject).toHaveBeenCalledWith("E:\\usb\\old.toma");
    expect(host.restoreProject).toHaveBeenCalledWith("E:\\usb\\old.toma");
  });

  it("makes new projects in the folder the user chose, from then on by full path", async () => {
    const { client, base, opened } = setup();
    expect(client.defaultFolder).toBe(WORK);
    await client.createProject({ name: "one", folder: client.defaultFolder });
    await client.pickNewProjectsFolder!();
    expect([client.defaultFolder, client.newProjectsElsewhere]).toEqual(["E:\\films", true]);
    expect((await client.createProject({ name: "two", folder: client.defaultFolder })).id).toBe("E:\\films\\two.toma");
    expect(base.calls.map((c) => c[0])).toEqual(["createProject"]);
    expect(opened.get("E:\\films")!.calls[0]).toEqual(["createProject", { name: "two", folder: "" }]);
    await client.resetNewProjectsFolder!();
    expect(client.defaultFolder).toBe(WORK);
  });

  it("closes folders long left, never the one shown nor one still working", async () => {
    const { client, opened } = setup();
    for (let i = 0; i < 6; i++) {
      const id = `D:\\p${i}\\cut.toma`;
      await client.openProject(id);
      client.showing!(id);
      if (i === 0) void client.exportVideo!(id, {});
    }
    expect([...opened].filter(([, f]) => f.calls.some((c) => c[0] === "close")).map(([k]) => k)).toEqual(["D:\\p1"]);
    client.stopAgent!("chat-1");
    expect(opened.get("D:\\p0")!.calls.at(-1)).toEqual(["stopAgent", "chat-1"]);
  });

  it("says an engine stopped only for the project shown, and restarts that one", async () => {
    const { client, opened, base } = setup();
    const said = vi.fn();
    client.onEngineExit!(said);
    for (const p of ["a", "b"]) await client.openProject(`D:\\${p}\\cut.toma`);
    client.showing!("D:\\b\\cut.toma");
    opened.get("D:\\a")!.exit();
    expect(said).not.toHaveBeenCalled();
    opened.get("D:\\b")!.exit();
    expect(said).toHaveBeenCalledTimes(1);
    await client.restartEngine!();
    expect(opened.get("D:\\b")!.calls.at(-1)).toEqual(["restartEngine"]);
    expect(base.calls.some((c) => c[0] === "restartEngine")).toBe(false);
  });

  it("keeps a project made in a folder inside the workspace on Home, with the engine of that folder", async () => {
    const clients = `${WORK}\\Clients`;
    const one = `${clients}\\one.toma`;
    const { client, base, opened, host } = setup({ recentProjects: async () => [{ path: one, opened: 9, present: true }, { path: `${WORK}\\here.toma`, opened: 8, present: true }] }, clients);
    expect((await client.createProject({ name: "one", folder: client.defaultFolder })).id).toBe(one);
    // Asked again first: the folder's drive can have come back.
    expect(host.newProjectsFolder).toHaveBeenCalled();
    expect((await client.listRecents()).map((r) => r.id)).toEqual([one, "here.toma"]);
    expect(client.projectAt!(one)).toBe(one);
    // Still so once new projects go elsewhere: its media is beside it.
    await client.resetNewProjectsFolder!();
    expect((await client.listRecents()).map((r) => r.id)).toEqual([one, "here.toma"]);
    expect(client.projectAt!(one)).toBe(one);
    await client.openProject(one);
    expect(opened.get(clients)!.calls.at(-1)).toEqual(["openProject", "one.toma"]);
    expect(base.calls).toEqual([]);
  });

  it("restarts the engine that stopped, not the one of the project shown", async () => {
    const { client, base, opened } = setup();
    const said = vi.fn();
    client.onEngineExit!(said);
    await client.openProject("D:\\a\\cut.toma");
    client.showing!("D:\\a\\cut.toma");
    base.exit();
    expect(said).toHaveBeenCalledTimes(1);
    await client.restartEngine!();
    const restarted = (f: ReturnType<typeof fake>) => f.calls.filter((c) => c[0] === "restartEngine").length;
    expect([restarted(base), restarted(opened.get("D:\\a")!)]).toEqual([1, 0]);
    // Once is enough.
    await client.restartEngine!();
    expect(restarted(base)).toBe(1);
  });

  it("starts a new engine for a project whose engine stopped before the person went Home", async () => {
    const { client, base, opened, open } = setup();
    await client.openProject("D:\\a\\cut.toma");
    client.showing!("D:\\a\\cut.toma");
    const first = opened.get("D:\\a")!;
    first.exit();
    client.showing!(null);
    expect(first.calls.at(-1)).toEqual(["close"]);
    await client.restartEngine!();
    expect(base.calls.some((c) => c[0] === "restartEngine")).toBe(false);
    await client.openProject("D:\\a\\cut.toma");
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("shows a project elsewhere in Explorer by its whole path, open or not", async () => {
    const { client, base } = setup();
    await client.revealPath!("D:\\a\\cut.toma");
    await client.openProject("D:\\a\\cut.toma");
    await client.revealPath!("D:\\a\\cut.toma");
    expect(base.calls).toEqual([["revealPath", "D:\\a\\cut.toma"], ["revealPath", "D:\\a\\cut.toma"]]);
  });
});
