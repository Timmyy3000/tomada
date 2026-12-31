import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "../../domain/types";
import type { TomadaClient } from "../client";
import type { DesktopEngineClient } from "../desktop";
import type { HomeLooks, Look } from "../homeLooks";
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
    exportFolders: () => ({ video: [folder], project: [folder] }),
    enginePicture: say("enginePicture", (id: string) => `${folder}|${id}`),
    showing: say("showing", () => {}),
    stopAgent: say("stopAgent", () => {}),
    signedInAnew: say("signedInAnew", () => {}),
    onEngineExit: (cb: () => void) => (exits.add(cb), () => exits.delete(cb)),
    revealPath: say("revealPath", async () => {}),
    restartEngine: async () => void calls.push(["restartEngine"]),
    close: say("close", () => {}),
  };
  return { client: client as unknown as DesktopEngineClient, calls, exit: () => exits.forEach((cb) => cb()) };
}

/** `roots`: what the native side has noted, which outlasts the app. */
function setup(over: Partial<ProjectsHost> = {}, newFolder: string | null = null, roots = new Map<string, boolean>(), media: { here: string[]; beside: string[]; all: string[]; unsure?: { here?: string[]; beside?: string[] } } = { here: [], beside: [], all: [] }, looks?: HomeLooks) {
  const finds = (which: string[], maybe: string[] = []) => vi.fn(async () => ({ found: new Set(which), maybe: new Set(maybe), all: which.length + maybe.length === media.all.length }));
  const base = fake(WORK);
  Object.assign(base.client, { mediaFound: finds(media.here, media.unsure?.here) });
  const opened = new Map<string, ReturnType<typeof fake>>();
  const open = vi.fn(async (folder: string) => {
    const f = fake(folder);
    Object.assign(f.client, { mediaFound: finds(media.beside, media.unsure?.beside) });
    opened.set(folder, f);
    return f.client;
  });
  const host: ProjectsHost = {
    openChosenProject: vi.fn(async (p: string) => p),
    lookAtChosenProject: vi.fn(async (p: string) => p),
    projectFiles: vi.fn(async (paths: string[]) => paths.map(() => null)),
    recentProjects: async () => [],
    forgetProject: vi.fn(async () => {}),
    restoreProject: vi.fn(async () => {}),
    projectRooted: vi.fn(async (p: string) => roots.get(p) ?? null),
    rootProject: vi.fn(async (p: string, own: boolean, made = false) => void ((made || !roots.has(p)) && roots.set(p, own))),
    newProjectsFolder: vi.fn(async () => null),
    pickNewProjectsFolder: async () => "E:\\films",
    resetNewProjectsFolder: vi.fn(async () => {}),
    pickProjectFolder: async () => "F:\\client",
    useForNewProjects: vi.fn(async () => {}),
    folderProblem: async () => null,
    ...over,
  };
  return { base, opened, open, host, client: withProjectsAnywhere(base.client, WORK, open, host, newFolder, looks) as TomadaClient & { close(): void } };
}

describe("projects anywhere", () => {
  it("opens another version of a film with the engine that has its file, wherever that is", async () => {
    const { client, base, opened, open, host } = setup();
    const film = "E:\\jobs\\spot.toma";
    const short = `${film}?version=short`;
    expect(isElsewhere(short)).toBe(true);
    expect((await client.openProject(film)).id).toBe(film);
    client.showing!(film);
    expect((await client.openProject(short)).id).toBe(short);
    const there = opened.get("E:\\jobs")!;
    expect(there.calls.filter(([n]) => n === "openProject").map(([, id]) => id)).toEqual(["spot.toma", "spot.toma?version=short"]);
    client.showing!(short);
    await client.applyEdit(short, {} as never);
    expect(there.calls.at(-1)).toEqual(["applyEdit", "spot.toma?version=short", {}]);
    // The native side is asked for the file, never for a version of it; and that once.
    expect(vi.mocked(host.openChosenProject).mock.calls).toEqual([[film]]);
    expect(open).toHaveBeenCalledTimes(1);
    // Not on screen yet: the file is found first.
    client.showing!(null);
    expect((await client.openProject("here.toma?version=short")).id).toBe("here.toma?version=short");
    expect(base.calls.filter(([n]) => n === "openProject").map(([, id]) => id)).toEqual(["here.toma", "here.toma?version=short"]);
  });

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

  it("says of each project where its own exports go", async () => {
    const { client } = setup();
    await client.openProject("D:\\films\\cut.toma");
    expect(client.exportFolders!("D:\\films\\cut.toma").video).toEqual(["D:\\films"]);
    expect(client.exportFolders!("cut.toma").video).toEqual([WORK]);
  });

  it("tells the chats of every folder that the person signed in anew", async () => {
    const { client, base, opened } = setup();
    await client.openProject("D:\\films\\cut.toma");
    client.signedInAnew!("codex");
    for (const f of [base, opened.get("D:\\films")!]) expect(f.calls).toContainEqual(["signedInAnew", "codex"]);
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

  it("makes one project in a folder picked for it alone, and changes where new ones go only when told to", async () => {
    const { client, opened, host } = setup();
    const folder = (await client.pickProjectFolder!())!;
    expect((await client.createProject({ name: "ad", folder })).id).toBe("F:\\client\\ad.toma");
    expect(opened.get("F:\\client")!.calls[0]).toEqual(["createProject", { name: "ad", folder: "" }]);
    // Which remembers it, so it is in Recent and opens after a restart.
    expect(host.openChosenProject).toHaveBeenCalledWith("F:\\client\\ad.toma");
    expect(client.defaultFolder).toBe(WORK);
    await client.useForNewProjects!(folder);
    expect(host.useForNewProjects).toHaveBeenCalledWith(folder);
    expect([client.defaultFolder, client.newProjectsElsewhere]).toEqual([folder, true]);
    // The Tomada folder is where they go when none is chosen.
    await client.useForNewProjects!(WORK);
    expect(host.resetNewProjectsFolder).toHaveBeenCalled();
    expect([client.defaultFolder, client.newProjectsElsewhere]).toEqual([WORK, false]);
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

  const CLIENTS = `${WORK}\\Clients`;
  const ONE = `${CLIENTS}\\one.toma`;
  const chosen = { recentProjects: async () => [{ path: ONE, opened: 9, present: true }, { path: `${WORK}\\here.toma`, opened: 8, present: true }] };

  it("keeps a project made in a folder inside the workspace on Home, with the engine of that folder, also after a restart", async () => {
    const roots = new Map<string, boolean>();
    const first = setup(chosen, CLIENTS, roots);
    expect((await first.client.createProject({ name: "one", folder: first.client.defaultFolder })).id).toBe(ONE);
    // Asked again first: the folder's drive can have come back.
    expect(first.host.newProjectsFolder).toHaveBeenCalled();
    expect((await first.client.listRecents()).map((r) => r.id)).toEqual([ONE, "here.toma"]);
    expect(first.base.calls).toEqual([]);
    // The app starts again, and new projects go elsewhere by now: its media is still found from its folder.
    const again = setup(chosen, null, roots);
    expect((await again.client.listRecents()).map((r) => r.id)).toEqual([ONE, "here.toma"]);
    for (const id of [ONE, "Clients/one.toma"]) expect((await again.client.openProject(id)).id).toBe(ONE);
    expect(again.opened.get(CLIENTS)!.calls.filter((c) => c[0] === "openProject")).toHaveLength(2);
    expect(again.base.calls).toEqual([]);
  });

  it("opens an existing project from the workspace unless its own folder finds all that does and more", async () => {
    const all = ["a", "b", "new"];
    const cases: [here: string[], beside: string[], opens: "workspace" | "folder", noted: boolean | undefined][] = [
      [[], [], "workspace", undefined],
      // All there: nothing to ask its folder about, and nothing to note.
      [all, [], "workspace", undefined],
      // An editable copy brought here: its copies are found either way, its newest import only from its own folder.
      [["a", "b"], all, "folder", true],
      [["a", "b"], ["a"], "workspace", false],
      // Each has something the other lacks, or both the same: no telling, so it stays and nothing is noted.
      [["a"], ["b", "new"], "workspace", undefined],
      [["a"], ["a"], "workspace", undefined],
    ];
    for (const [here, beside, opens, noted] of cases) {
      const roots = new Map<string, boolean>();
      const { client, open, opened } = setup(chosen, CLIENTS, roots, { here, beside, all });
      const why = `${here} / ${beside}`;
      expect([why, (await client.openProject("Clients/one.toma")).id]).toEqual([why, opens === "folder" ? ONE : "Clients/one.toma"]);
      expect([why, roots.get(ONE)]).toEqual([why, noted]);
      if (here.length === all.length) expect(open).not.toHaveBeenCalled();
      // The folder that lost has no engine left running.
      else expect([why, opened.get(CLIENTS)!.calls.some((c) => c[0] === "close")]).toEqual([why, opens === "workspace"]);
    }
  });

  it("keeps the engine of a folder that was running already, though another project there opens from the workspace", async () => {
    const { client, opened } = setup(chosen, CLIENTS, new Map([[ONE, true]]), { here: ["a"], beside: ["a"], all: ["a", "b"] });
    await client.openProject(ONE);
    expect((await client.openProject("Clients/two.toma")).id).toBe("Clients/two.toma");
    expect(opened.get(CLIENTS)!.calls.some((c) => c[0] === "close")).toBe(false);
  });

  it("notes a folder only by files it is sure of", async () => {
    const all = ["a", "b"];
    for (const media of [
      // Its folder has more for certain, but the workspace may have it too; and the other way round.
      { here: ["a"], beside: all, all, unsure: { here: ["b"] } },
      { here: [], beside: ["a"], all, unsure: { here: ["b"] } },
      { here: ["a"], beside: [], all, unsure: { beside: ["a", "b"] } },
    ]) {
      const roots = new Map<string, boolean>();
      const { client } = setup(chosen, CLIENTS, roots, media);
      expect((await client.openProject("Clients/one.toma")).id).toBe("Clients/one.toma");
      expect([media, roots.size]).toEqual([media, 0]);
    }
  });

  it("notes a new project's folder over what was noted for one of that name that is gone", async () => {
    const roots = new Map([[ONE, false]]);
    const { client } = setup(chosen, CLIENTS, roots);
    await client.createProject({ name: "one", folder: client.defaultFolder });
    expect(roots.get(ONE)).toBe(true);
  });

  it("removes a project in a folder of the workspace from both lists, and puts it back in both", async () => {
    const { client, base, host } = setup(chosen);
    await client.removeRecent("Clients/one.toma");
    expect(base.calls).toEqual([["removeRecent", "Clients/one.toma"]]);
    expect(host.forgetProject).toHaveBeenCalledWith(ONE);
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

describe("cards on Home of projects nobody opened", () => {
  beforeEach(() => {
    const kept = new Map<string, Blob>();
    const cache = { put: async (at: string, r: { blob(): Promise<Blob> }) => void kept.set(at, await r.blob()), match: async (at: string) => (kept.has(at) ? { blob: async () => kept.get(at)! } : undefined), delete: async (at: string) => kept.delete(at) };
    vi.stubGlobal("caches", { open: async () => cache });
    vi.stubGlobal("Response", class { constructor(private readonly body: Blob) {} blob = async () => this.body; });
    let made = 0;
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: () => `blob:${++made}`, revokeObjectURL: vi.fn() }));
  });
  afterEach(() => vi.unstubAllGlobals());

  const DAY = 86_400_000;
  const live = () => new AbortController().signal;
  const found: Look = { name: "Low tide", duration: 900, fps: 30, empty: false, frame: 30, picture: new Blob(["a face"]) };
  /** Home with one project found in the workspace, whose file is as `file` says. */
  function home(look: () => Promise<Look | string | null>, file: { modified: number; settled: boolean } | null = { modified: DAY, settled: true }, over: Partial<ProjectsHost> = {}) {
    const state = { file };
    const looks = { look: vi.fn(look), stop: vi.fn() };
    const it = setup({ projectFiles: async (paths) => paths.map(() => state.file), ...over }, null, new Map(), undefined, looks as unknown as HomeLooks);
    it.base.client.listRecents = async () => [{ id: "cut 7.toma", name: "cut 7", folder: WORK, path: `${WORK}\\cut 7.toma`, modifiedAt: 0, openedAt: 0, duration: 0, fps: 0, missing: false }];
    return { ...it, looks, state, card: async () => (await it.client.listRecents())[0]! };
  }

  it("asks for a look, and then shows picture, name, length and day, also after a restart", async () => {
    const h = home(async () => found);
    const first = await h.card();
    expect(first).toMatchObject({ name: "cut 7", modifiedAt: DAY, card: "wanted" });
    expect(h.looks.look).not.toHaveBeenCalled();
    const now = await h.client.lookAtRecent!(first, live());
    expect(h.looks.look).toHaveBeenCalledWith(WORK, "cut 7.toma", undefined, expect.anything());
    expect(now).toMatchObject({ id: "cut 7.toma", name: "Low tide", duration: 900, fps: 30, modifiedAt: DAY, thumbnailUrl: "blob:1" });
    expect(now!.card).toBeUndefined();
    const again = home(async () => found);
    const after = await again.card();
    expect([after.name, after.card, !!after.thumbnailUrl]).toEqual(["Low tide", undefined, true]);
  });

  it("wants a new one once the file has changed, from the same frame, and keeps the old one until then", async () => {
    const h = home(async () => found);
    await h.client.lookAtRecent!(await h.card(), live());
    // Also an older file put in its place.
    for (const modified of [2 * DAY, DAY / 2]) {
      h.state.file = { modified, settled: true };
      const card = await h.card();
      expect(card).toMatchObject({ card: "wanted", name: "Low tide" });
      expect(card.thumbnailUrl).toBeDefined();
      await h.client.lookAtRecent!(card, live());
      expect(h.looks.look).toHaveBeenLastCalledWith(WORK, "cut 7.toma", 30, expect.anything());
      expect((await h.card()).card).toBeUndefined();
    }
  });

  it.each([
    ["empty", { ...found, empty: true, picture: null }, "empty"],
    ["newer", "newer", "newer"],
    ["unreadable", "unreadable", "unreadable"],
    ["none", { ...found, picture: null }, "none"],
  ] as const)("says that it is %s, and looks again only when the file has changed", async (_, look, card) => {
    const h = home(async () => look);
    expect((await h.client.lookAtRecent!(await h.card(), live()))!.card).toBe(card);
    expect((await h.card()).card).toBe(card);
    h.state.file = { modified: 2 * DAY, settled: true };
    expect((await h.card()).card).toBe("wanted");
  });

  it("never sends the engine to a file it would write to, or one that doesn't answer", async () => {
    const h = home(async () => found, { modified: DAY, settled: false });
    const card = await h.card();
    expect(card.card).toBe("none");
    expect(await h.client.lookAtRecent!(card, live())).toBeNull();
    h.state.file = null;
    expect((await h.card()).card).toBeUndefined();
    expect(await h.client.lookAtRecent!(card, live())).toBeNull();
    expect(h.looks.look).not.toHaveBeenCalled();
  });

  it("stops looking when a project is opened or made, and leaves a card that was stopped as it was", async () => {
    const h = home(async () => null);
    const card = await h.card();
    expect(await h.client.lookAtRecent!(card, live())).toBeNull();
    await h.client.openProject("cut 7.toma");
    await h.client.createProject({ name: "b", folder: WORK });
    expect(h.looks.stop).toHaveBeenCalledTimes(2);
    expect((await h.card()).card).toBe("wanted");
  });

  it("looks at one chosen elsewhere from its own folder, without opening it or moving it up in Recent", async () => {
    const h = home(async () => found, undefined, { recentProjects: async () => [{ path: "E:\\jobs\\spot.toma", opened: 9, present: true }] });
    const [spot] = await h.client.listRecents();
    expect(await h.client.lookAtRecent!(spot!, live())).toMatchObject({ id: "E:\\jobs\\spot.toma", name: "Low tide", openedAt: 9 });
    expect(h.looks.look).toHaveBeenCalledWith("E:\\jobs", "spot.toma", undefined, expect.anything());
    expect(h.host.lookAtChosenProject).toHaveBeenCalledWith("E:\\jobs\\spot.toma");
    expect(h.host.openChosenProject).not.toHaveBeenCalled();
    expect(h.open).not.toHaveBeenCalled();
  });
});
