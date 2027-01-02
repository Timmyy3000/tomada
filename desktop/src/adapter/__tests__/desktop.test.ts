import { describe, expect, it, vi } from "vitest";
import { startClient } from "..";
import { DesktopEngineClient, startDesktopEngine } from "../desktop";
import type { ExportResult } from "../client";
import { ENGINE_CONTRACT, EngineClient } from "../engine/engineClient";
import type { Host } from "../host/host";
import { note } from "../host/note";
import { FakeTransport, initResult, toolResult } from "../engine/__tests__/fakeTransport";

vi.mock("../host/note", () => ({ note: vi.fn() }));

const ROOT = "/home/ana/Tomada";

function fakeHost(over: Partial<Host> = {}): Host {
  return {
    isTauri: () => true,
    defaultWorkspace: async () => ROOT,
    homeFolder: async () => "/home/ana",
    ensureWorkspace: vi.fn(async () => {}),
    pickWorkspace: async () => null,
    pickMedia: async () => [],
    pickProject: async () => null,
    pickProjects: async () => [],
    lookAtProject: async () => true,
    allowFootage: async () => {},
    projectsDone: async () => {},
    openChosenProject: async (path) => path,
    lookAtChosenProject: async (path) => path,
    reviewLook: async (film) => ({ folder: `${film}.review`, stamp: null, text: null, answers: {} }),
    reviewWrite: async () => null,
    reviewPicture: async () => {},
    projectFiles: async (paths) => paths.map(() => null),
    recentProjects: async () => [],
    forgetProject: async () => {},
    restoreProject: async () => {},
    projectRooted: async () => null,
    rootProject: async () => {},
    newProjectsFolder: async () => null,
    pickNewProjectsFolder: async () => null,
    resetNewProjectsFolder: async () => {},
    pickProjectFolder: async () => null,
    useForNewProjects: async () => {},
    folderProblem: async () => null,
    showWorkspace: async () => {},
    revealPath: async () => {},
    playVideo: async () => {},
    listProjects: async () => [],
    ensureInWorkspace: async (_root, abs) => `media/${abs.split("/").pop()}`,
    prepareExport: vi.fn(async (_root: string, dir: string, name: string) => `${dir}/${name}`),
    removeExportScraps: vi.fn(async () => {}),
    previewFolder: async () => ({ folder: ".tomada-preview/e", files: [], remove: async () => {}, bytes: async () => 0, free: async () => null }),
    fileOnDisk: vi.fn(async () => true),
    outsideMedia: vi.fn(async (_project: string, paths: string[]) => paths.map(() => ({ state: "ready" as const, network: false }))),
    answerOutsideMedia: vi.fn(async () => null),
    resolveInWorkspace: (root, rel) => `${root}/${rel}`,
    fileUrl: (abs) => `asset://${abs}`,
    lastWorkspace: () => null,
    rememberWorkspace: vi.fn(),
    reportRoots: vi.fn(async () => {}),
    reportProjects: vi.fn(async () => {}),
    ...over,
  };
}

function engine(contract = ENGINE_CONTRACT) {
  const t = new FakeTransport();
  t.responder = (m) => (m.method === "initialize" ? initResult(m.id!, contract) : undefined);
  return t;
}

describe("startClient", () => {
  it("uses the demo client outside the desktop app", async () => {
    expect((await startClient(() => false)).mode).toBe("demo");
  });
});

describe("the live preview's engine", () => {
  it("is started ahead of time, and goes from project to project and from folder to folder", async () => {
    const engines: { open: ReturnType<typeof vi.fn>; close: ReturnType<typeof vi.fn> }[] = [];
    const start = vi.fn(async () => {
      const e = { send: vi.fn(), onLine: vi.fn((hear: (line: string) => void) => queueMicrotask(() => hear('{"id":9,"closed":{}}'))), onExit: vi.fn(), open: vi.fn(async (_id: number, _line: string, _bytes: number, _folder?: string) => null), close: vi.fn(async () => {}) };
      engines.push(e);
      return e;
    });
    const client = new DesktopEngineClient(engine(), ROOT, fakeHost(), undefined, undefined, start);
    expect(start).not.toHaveBeenCalled();
    await client.connect();
    expect(start).toHaveBeenCalledTimes(1);
    const live = await client.liveEngine!("a.toma");
    await client.connect(); // every project that is opened asks for the connection
    expect(start).toHaveBeenCalledTimes(1);
    await live.close(9);
    client.close();
    const elsewhere = new DesktopEngineClient(engine(), "D:/films", fakeHost(), undefined, undefined, start);
    await elsewhere.connect();
    const next = await elsewhere.liveEngine!("b.toma");
    await next.open(1, "{}", 0);
    expect(engines[0]!.open).toHaveBeenCalledWith(1, "{}", 0, "D:/films");
    expect(start).toHaveBeenCalledTimes(1);
    expect(engines[0]!.close).not.toHaveBeenCalled();
    await next.close();
    expect(engines[0]!.close).toHaveBeenCalledTimes(1);
  });
});

describe("startDesktopEngine", () => {
  it("starts the engine in the default workspace and checks its contract", async () => {
    const os = fakeHost();
    const spawn = vi.fn(async () => engine());
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const client = await startDesktopEngine(os, spawn, null);
    expect(client.mode).toBe("engine");
    expect(spawn).toHaveBeenCalledWith(ROOT);
    expect(os.ensureWorkspace).toHaveBeenCalledWith(ROOT);
    expect(os.rememberWorkspace).toHaveBeenCalledWith(ROOT);
    expect(os.reportRoots).toHaveBeenCalledWith([ROOT]); // roots.json, for agents' engines
    expect(warn).not.toHaveBeenCalled();
    warn.mockRestore();
  });

  it("exports in another engine on the same workspace, so edits go on while it renders", async () => {
    const os = fakeHost();
    const spawn = vi.fn(async () => engine());
    const client = await startDesktopEngine(os, spawn, null);
    expect(client.backgroundExport).toBe(true);
    const options = (client as unknown as { options: { exportEngine(): Promise<unknown>; removeExportScraps(o: string): Promise<void> } }).options;
    await options.exportEngine();
    // Not for an agent: this one may read what is being brought in.
    expect(spawn.mock.calls.map((c: unknown[]) => [c[0], !!c[1]])).toEqual([[ROOT, false], [ROOT, false]]);
    await options.removeExportScraps("exports/Cut.mp4");
    expect(os.removeExportScraps).toHaveBeenCalledWith(ROOT, "exports/Cut.mp4");
    expect(new DesktopEngineClient(engine(), ROOT, os).backgroundExport).toBe(false);
  });

  it("says where exports go, from the person's own folder on, and the whole of it", async () => {
    const at = async (folder: string, homeFolder: () => Promise<string>) => {
      const os = fakeHost({ homeFolder });
      const client = new DesktopEngineClient(engine(), folder, os);
      await new Promise((r) => setTimeout(r));
      return client.exportFolders();
    };
    const parts = ["Documents", "Tomada", "exports"];
    expect(await at("C:\\Users\\Anna\\Documents\\Tomada", async () => "C:\\Users\\Anna")).toEqual({ video: parts, project: parts, path: "C:\\Users\\Anna\\Documents\\Tomada\\exports" });
    expect(await at("\\\\?\\UNC\\server\\films", async () => "C:\\Users\\Anna")).toMatchObject({ video: ["\\\\server", "films", "exports"], path: "\\\\server\\films\\exports" });
    // Their own folder not known: all of it. The place not known: nothing.
    expect((await at("C:\\Users\\Anna\\Documents", () => Promise.reject(new Error("no")))).video).toEqual(["C:", "Users", "Anna", "Documents", "exports"]);
    expect(await at("C:\\films\\..\\..", async () => "/home/ana")).toEqual({ video: [], project: [] });
  });

  // The host grants file access to the default workspace only, so any other folder would fail at start.
  it.each([
    ["remembered", "/data/My Work", null],
    ["given at launch", null, "/data/Launch"],
  ])("ignores a %s workspace other than the default, with a warning", async (_what, last, given) => {
    const os = fakeHost({ lastWorkspace: () => last });
    const spawn = vi.fn(async () => engine());
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    await startDesktopEngine(os, spawn, given);
    expect(spawn).toHaveBeenCalledWith(ROOT);
    expect(os.ensureWorkspace).toHaveBeenCalledWith(ROOT);
    expect(warn).toHaveBeenCalledWith(expect.stringContaining(`"${given ?? last}" can't be opened yet`));
    warn.mockRestore();
  });

  it("never goes back to the folder an older build remembered, Documents\\Tomada Test", async () => {
    const documents = "C:\\Users\\ana\\Documents";
    const root = `${documents}\\Tomada`;
    const os = fakeHost({ defaultWorkspace: async () => root, lastWorkspace: () => `${documents}\\Tomada Test` });
    const spawn = vi.fn(async () => engine());
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const client = await startDesktopEngine(os, spawn, null);
    expect(spawn).toHaveBeenCalledWith(root);
    // What it remembers and tells agents' engines from now on is the new folder alone.
    expect(os.rememberWorkspace).toHaveBeenCalledWith(root);
    expect(os.reportRoots).toHaveBeenCalledWith([root]);
    expect(client.defaultFolder).toBe(root);
    expect(client.projectAt(`${documents}\\Tomada Test\\Cut.toma`)).toBeNull();
    expect(client.projectAt(`${root}\\Cut.toma`)).toBe("Cut.toma");
    vi.mocked(console.warn).mockRestore();
  });

  it("takes the default workspace written another way without a warning", async () => {
    const os = fakeHost({ defaultWorkspace: async () => "C:\\Users\\ana\\Documents\\Tomada" });
    const spawn = vi.fn(async () => engine());
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    await startDesktopEngine(os, spawn, "c:/users/ana/Documents/Tomada/");
    expect(spawn).toHaveBeenCalledWith("C:\\Users\\ana\\Documents\\Tomada");
    expect(warn).not.toHaveBeenCalled();
    warn.mockRestore();
  });

  it("stops the engine and explains when its contract doesn't match the pin", async () => {
    const t = engine("0.9.0");
    await expect(startDesktopEngine(fakeHost(), async () => t, null)).rejects.toThrow(new RegExp(`needs engine contract ${ENGINE_CONTRACT.replaceAll(".", "\\.")}.*reports 0\\.9\\.0`));
    expect(t.closed).toBe(true);
  });

  it("explains when the engine can't be spawned", async () => {
    await expect(
      startDesktopEngine(
        fakeHost(),
        async () => {
          throw new Error("Tomada’s engine is missing from this build.");
        },
        null,
      ),
    ).rejects.toThrow(/missing from this build/);
  });
});

describe("DesktopEngineClient", () => {
  it("imports picked files by their path inside the workspace, copying outside ones in", async () => {
    const os = fakeHost({
      pickMedia: async () => ["/Users/ana/Desktop/a.mp4", "/Users/ana/Desktop/b.mov"],
      ensureInWorkspace: async (_root, abs) => {
        if (abs.endsWith("b.mov")) throw new Error("disk full");
        return "media/a.mp4";
      },
    });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const importPaths = vi.spyOn(client, "importPaths").mockResolvedValue({ imported: [], rejected: [] });
    const r = await client.pickAndImport("p.toma");
    expect(importPaths).toHaveBeenCalledWith("p.toma", [`${ROOT}/media/a.mp4`]);
    expect(r!.rejected).toEqual([{ name: "b.mov", reason: "Couldn’t copy it into the workspace: disk full" }]);
  });

  // New project passes the client's own default folder back; the engine must get a path at the workspace root.
  it("creates a project in its default folder at the workspace root", async () => {
    const t = engine();
    const responder = t.responder!;
    t.responder = (m) =>
      m.method === "tools/call" && (m.params as { name: string }).name === "project_create"
        ? toolResult(m.id!, { code: "stop", message: "stop here" }, true)
        : responder(m);
    const client = new DesktopEngineClient(t, ROOT, fakeHost());
    expect(client.defaultFolder).toBe(ROOT);
    await client.createProject({ name: "Untitled project", folder: client.defaultFolder }).catch(() => {});
    const call = t.sent.find((m) => m.method === "tools/call" && (m.params as { name: string }).name === "project_create");
    expect((call!.params as { arguments: { project: string } }).arguments.project).toBe("Untitled project.toma");
  });

  it("refuses a ~ folder, which the engine would take as a folder named ~", async () => {
    const t = engine();
    const client = new DesktopEngineClient(t, ROOT, fakeHost());
    await expect(client.createProject({ name: "A", folder: "~/Tomada" })).rejects.toThrow(`Choose a folder inside the workspace (${ROOT}).`);
    expect(t.sent.some((m) => m.method === "tools/call")).toBe(false);
  });

  it("returns null when the dialog is cancelled", async () => {
    const client = new DesktopEngineClient(engine(), ROOT, fakeHost());
    expect(await client.pickAndImport("p.toma")).toBeNull();
  });

  it("lists saved projects from the workspace after this session's recents", async () => {
    const os = fakeHost({ listProjects: async () => ["Launch cut.toma"] });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const recents = await client.listRecents();
    expect(recents).toEqual([expect.objectContaining({ id: "Launch cut.toma", name: "Launch cut", path: `${ROOT}/Launch cut.toma`, openedAt: 0, fps: 0 })]);
  });

  it("a removed workspace project stays off the list, and Undo brings back one card", async () => {
    const os = fakeHost({ listProjects: async () => ["Launch cut.toma", "Teaser.toma"] });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const [launch] = await client.listRecents();
    await client.removeRecent(launch!.id);
    expect((await client.listRecents()).map((r) => r.id)).toEqual(["Teaser.toma"]);
    await client.restoreRecent(launch!);
    expect((await client.listRecents()).map((r) => r.id).sort()).toEqual(["Launch cut.toma", "Teaser.toma"]);
  });

  it("a removed project opened this session stays off the list, and Undo brings back one card", async () => {
    const os = fakeHost({ listProjects: async () => ["Launch cut.toma"] });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const opened = { ...(await client.listRecents())[0]!, openedAt: 1_700_000_000_000 };
    await client.restoreRecent(opened); // as if opened: it is now one of this session's recents
    expect(await client.listRecents()).toEqual([opened]);
    await client.removeRecent(opened.id);
    expect(await client.listRecents()).toEqual([]);
    await client.restoreRecent(opened);
    expect(await client.listRecents()).toEqual([opened]);
  });

  it("reports the project shown and the revision shown to the session record, and nothing on Home", async () => {
    const M = "a".repeat(64);
    let head = 4;
    const t = engine();
    const responder = t.responder!;
    t.responder = (m) => {
      const name = (m.params as { name?: string } | undefined)?.name;
      if (name === "project_status")
        return toolResult(m.id!, {
          contract: ENGINE_CONTRACT,
          revision: head,
          head_revision: head,
          state_hash: String(head),
          state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [{ id: "v", media: M, stream: "video", track: 0, start: "0", source_in: "0", duration: "1" }] } },
          media: [{ hash: M, name: "a.mp4", path: "media/a.mp4", bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
          branches: [{ name: "main", tip: head, can_undo: true, can_redo: false }],
        });
      if (name === "edit_apply") return toolResult(m.id!, { revision: ++head, parent: head - 1, state_hash: "x", retried: false });
      return responder(m);
    };
    const os = fakeHost();
    const client = new DesktopEngineClient(t, ROOT, os);
    await client.openProject("Cut.toma");
    expect(os.reportProjects).not.toHaveBeenCalled(); // opened is not shown yet
    client.showing("Cut.toma");
    expect(os.reportProjects).toHaveBeenLastCalledWith([{ path: `${ROOT}/Cut.toma`, branch: "main", revision: 4 }]);
    await client.applyEdit("Cut.toma", { type: "move", clipIds: ["v"], delta: 3 });
    expect(os.reportProjects).toHaveBeenLastCalledWith([{ path: `${ROOT}/Cut.toma`, branch: "main", revision: 5 }]);
    // An agent moves the head; the app reloads (as the auto-refresh does) and the record follows.
    head = 7;
    await client.openProject("Cut.toma");
    expect(os.reportProjects).toHaveBeenLastCalledWith([{ path: `${ROOT}/Cut.toma`, branch: "main", revision: 7 }]);
    client.showing(null);
    expect(os.reportProjects).toHaveBeenLastCalledWith([]);
  });

  it("still lists this session's recents when the workspace can't be read", async () => {
    const client = new DesktopEngineClient(engine(), ROOT, fakeHost({ listProjects: async () => Promise.reject(new Error("denied")) }));
    expect(await client.listRecents()).toEqual([]);
  });
});

describe("engine contract", () => {
  it("is the one in engine-pin.json, so a pin bump can't drift from the client", async () => {
    const { ENGINE_CONTRACT } = await import("../engine/engineClient");
    const { ENGINE_PIN } = await import("../host/engineVersion");
    expect(ENGINE_CONTRACT).toBe(ENGINE_PIN.contractVersion);
  });
});

describe("DesktopEngineClient.exportVideo", () => {
  /** An engine with one project open: a 1-frame clip of a.mp4, at `path` (relative to the root, or absolute). */
  function withProject(path = "media/a.mp4") {
    const t = engine();
    const responder = t.responder!;
    t.responder = (m) => {
      const name = (m.params as { name?: string } | undefined)?.name;
      if (name === "project_status")
        return toolResult(m.id!, {
          contract: ENGINE_CONTRACT,
          revision: 1,
          head_revision: 1,
          state_hash: "1",
          state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [{ id: "v", media: "m".repeat(64), stream: "video", track: 0, start: "0", source_in: "0", duration: "1" }] } },
          media: [{ hash: "m".repeat(64), name: "a.mp4", path, bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
          branches: [{ name: "main", tip: 1, can_undo: false, can_redo: false }],
        });
      return responder(m);
    };
    return t;
  }

  /** An export engine that answers initialize, never answers render_range, and exits when closed (unless `hangs`). */
  function exportEngineThat(onRender: (t: FakeTransport) => void, hangs = false) {
    const t = Object.assign(engine(), { exited: false });
    const responder = t.responder!;
    t.responder = (m) => ((m.params as { name?: string } | undefined)?.name === "render_range" ? void queueMicrotask(() => onRender(t)) : responder(m));
    const exit = t.exit.bind(t);
    t.exit = (code, tail) => {
      t.exited = true;
      exit(code, tail);
    };
    t.close = () => {
      t.closed = true;
      if (!hangs) queueMicrotask(() => t.exit(null));
    };
    return t;
  }

  it.each([
    ["crashes", (t: FakeTransport) => t.exit(3, "panicked"), { code: "engine_exited" }],
    ["takes too long", () => vi.advanceTimersByTime(4 * 3600_000), { code: "timeout", message: "The export took too long and was stopped. Nothing was saved." }],
  ] as const)("deletes the stopped export engine's scratch files when it %s", async (_, onRender, error) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const exporter = exportEngineThat(onRender);
      // Windows keeps a running engine's files open: scraps are deleted only once it has exited.
      const exitedWhenRemoved: boolean[] = [];
      const os = fakeHost({ removeExportScraps: vi.fn(async () => void exitedWhenRemoved.push(exporter.exited)) });
      const client = new DesktopEngineClient(withProject(), ROOT, os, async () => exporter);
      await client.openProject("Cut.toma");
      vi.mocked(note).mockClear();
      await expect(client.exportVideo("Cut.toma")).rejects.toMatchObject(error);
      // The log has when it started and how it ended, by the code alone.
      const [started, ended] = vi.mocked(note).mock.calls.map(([t]) => t).filter((t) => t.startsWith("export of "));
      expect(started).toMatch(/^export of \d+ frames at \d+ x \d+ started$/);
      expect(ended).toMatch(new RegExp(`^export of .* failed after [\\d.]+ s: ${error.code}$`));
      expect(os.removeExportScraps).toHaveBeenCalledWith(ROOT, "exports/Cut.mp4");
      expect(exitedWhenRemoved).toEqual([true]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("deletes the scratch files after 10 s even when the stopped export engine never exits", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const os = fakeHost();
      const client = new DesktopEngineClient(withProject(), ROOT, os, async () => exportEngineThat(() => vi.advanceTimersByTime(4 * 3600_000), true));
      await client.openProject("Cut.toma");
      const exporting = client.exportVideo("Cut.toma");
      const failed = expect(exporting).rejects.toMatchObject({ code: "timeout" });
      await vi.advanceTimersByTimeAsync(9_999);
      expect(os.removeExportScraps).not.toHaveBeenCalled(); // still waiting for it to exit
      await vi.advanceTimersByTimeAsync(1);
      await failed;
      expect(os.removeExportScraps).toHaveBeenCalledWith(ROOT, "exports/Cut.mp4");
    } finally {
      vi.useRealTimers();
    }
  });

  it("refuses media outside the workspace by name, saying why, before starting an export engine (not \"missing\")", async () => {
    const os = fakeHost();
    const exportEngine = vi.fn(async () => engine());
    const client = new DesktopEngineClient(withProject("D:/Footage/a.mp4"), ROOT, os, exportEngine);
    await client.openProject("Cut.toma");
    await expect(client.exportVideo("Cut.toma")).rejects.toMatchObject({
      code: "media",
      message: `a.mp4 can’t be exported. Export in this app can’t read files outside ${ROOT}. Choose Copy into workspace in Media to use it.`,
    });
    expect(exportEngine).not.toHaveBeenCalled();
  });

  it("asks before anything looks at media outside the workspace, once for all of it", async () => {
    let answer: "ask" | "ready" | "refused" = "ask";
    const os = fakeHost({
      outsideMedia: vi.fn(async (_project: string, paths: string[]) => paths.map(() => ({ state: answer, network: true }))),
      answerOutsideMedia: vi.fn(async (_project: string, _paths: string[], allow: boolean) => ((answer = allow ? "ready" : "refused"), null)),
      fileUrl: vi.fn((abs: string) => `asset://${abs}`),
    });
    const share = "//server/share/a.mp4";
    const client = new DesktopEngineClient(withProject(share), ROOT, os, async () => engine());
    const p = await client.openProject("Cut.toma");
    expect(os.outsideMedia).toHaveBeenCalledWith(`${ROOT}/Cut.toma`, [share]);
    expect(p.media[0]).toMatchObject({ status: "noPreview", asks: { path: share, network: true, refused: false } });
    // No URL: the web view asking for one is a look, as is the check that the file is there.
    expect(p.media[0]!.url).toBeUndefined();
    expect(os.fileOnDisk).not.toHaveBeenCalled();
    expect(os.fileUrl).not.toHaveBeenCalled();
    // Nor may the engine draw or play a timeline that uses it.
    expect(client.previewAudio("Cut.toma")).toBeNull();
    await expect(client.enginePicture("Cut.toma")!.frame(0, "still", new AbortController().signal)).rejects.toThrow("until you allow");
    await expect(client.exportProject("Cut.toma", "copy")).rejects.toThrow("Allow the ones outside");

    const refused = await client.answerOutsideMedia("Cut.toma", [p.media[0]!.id], false);
    expect(refused.media[0]).toMatchObject({ status: "noPreview", asks: { refused: true } });
    const allowed = await client.answerOutsideMedia("Cut.toma", [p.media[0]!.id], true);
    expect(os.answerOutsideMedia).toHaveBeenLastCalledWith(`${ROOT}/Cut.toma`, [share], true);
    expect(allowed.media[0]).toMatchObject({ status: "ready", url: `asset://${share}` });
    expect(allowed.media[0]!.asks).toBeUndefined();
    expect(client.previewAudio("Cut.toma")).not.toBeNull();
  });

  it("holds a timeline whose file is relinked to one outside, though the bytes are ones it knew", async () => {
    const os = fakeHost();
    const t = withProject("D:/Footage/a.mp4");
    const client = new DesktopEngineClient(t, ROOT, os, async () => engine());
    await client.openProject("Cut.toma");
    expect(client.previewAudio("Cut.toma")).not.toBeNull();
    t.responder = withProject("//server/share/a.mp4").responder!;
    vi.mocked(os.outsideMedia).mockImplementation(async (_project, paths) => paths.map(() => ({ state: "ask" as const, network: true })));
    await client.openProject("Cut.toma");
    expect(client.previewAudio("Cut.toma")).toBeNull();
  });

  it("shows an allowed file on a slow disk as looked for, not missing, and has it once it is found", async () => {
    let state: "looking" | "ready" = "looking";
    const os = fakeHost({ outsideMedia: vi.fn(async (_project: string, paths: string[]) => paths.map(() => ({ state, network: false }))) });
    const client = new DesktopEngineClient(withProject("D:/Footage/a.mp4"), ROOT, os, async () => engine());
    const p = await client.openProject("Cut.toma");
    expect(p.media[0]).toMatchObject({ status: "analyzing", looking: true });
    expect(p.media[0]!.url).toBeUndefined();
    state = "ready";
    expect((await client.lookAgain("Cut.toma"))[0]).toMatchObject({ status: "ready", url: "asset://D:/Footage/a.mp4" });
  });

  it("shows a project before its files have been looked for, holding what is outside, and then says what is there", async () => {
    const os = fakeHost({ fileOnDisk: vi.fn(async () => false) });
    const inside = new DesktopEngineClient(withProject("media/a.mp4"), ROOT, os);
    expect((await inside.openProject("Cut.toma", { quick: true })).media[0]!.status).toBe("ready");
    expect(os.fileOnDisk).not.toHaveBeenCalled();
    expect((await inside.lookAgain("Cut.toma"))[0]!.status).toBe("missing");

    const outside = new DesktopEngineClient(withProject("D:/Footage/a.mp4"), ROOT, os, async () => engine());
    expect((await outside.openProject("Cut.toma", { quick: true })).media[0]).toMatchObject({ status: "analyzing", looking: true });
    expect(os.outsideMedia).not.toHaveBeenCalled();
    expect(outside.previewAudio("Cut.toma")).toBeNull();
    expect((await outside.lookAgain("Cut.toma"))[0]!.status).toBe("ready");
  });

  it("offers no Allow for a path that can't be allowed", async () => {
    const os = fakeHost({ outsideMedia: vi.fn(async (_project: string, paths: string[]) => paths.map(() => ({ state: "blocked" as const, network: false }))) });
    const p = await new DesktopEngineClient(withProject("\\\\?\\GLOBALROOT\\Device\\Mup\\server\\share\\a.mp4"), ROOT, os).openProject("Cut.toma");
    expect(os.outsideMedia).toHaveBeenCalledTimes(1);
    expect(p.media[0]!.status).toBe("noPreview");
    expect(p.media[0]!.asks).toBeUndefined();
  });

  it("holds a timeline with new outside media before the host has answered about it", async () => {
    const t = withProject(`${ROOT}/media/a.mp4`);
    let answer = (_: { state: "ready"; network: boolean }[]) => {};
    const os = fakeHost({ outsideMedia: vi.fn(() => new Promise<{ state: "ready"; network: boolean }[]>((r) => (answer = r))) });
    const client = new DesktopEngineClient(t, ROOT, os, async () => engine());
    await client.openProject("Cut.toma");
    expect(client.previewAudio("Cut.toma")).not.toBeNull();
    // The next read of the project finds the clip's file outside.
    t.responder = withProject("D:/Footage/a.mp4").responder!;
    const again = client.openProject("Cut.toma");
    await vi.waitFor(() => expect(os.outsideMedia).toHaveBeenCalled());
    expect(client.previewAudio("Cut.toma")).toBeNull();
    answer([{ state: "ready", network: false }]);
    await again;
    expect(client.previewAudio("Cut.toma")).not.toBeNull();
  });

  it("takes a path that climbs out of the workspace for one outside, and allows nothing when the host doesn't answer", async () => {
    const os = fakeHost({ outsideMedia: vi.fn(async () => Promise.reject(new Error("no"))) });
    const p = await new DesktopEngineClient(withProject("media/../../../secret.mp4"), ROOT, os).openProject("Cut.toma");
    expect(os.outsideMedia).toHaveBeenCalledTimes(1);
    expect(p.media[0]).toMatchObject({ status: "noPreview", asks: { refused: true } });
    const inside = fakeHost();
    await new DesktopEngineClient(withProject(`${ROOT}/media/a.mp4`), ROOT, inside).openProject("Cut.toma");
    expect(inside.outsideMedia).not.toHaveBeenCalled();
  });

  it("says when an effect permission couldn't be saved", async () => {
    const t = withProject("media/a.mp4");
    const answer = t.responder!;
    t.responder = (m) => ((m.params as { name?: string } | undefined)?.name === "effect_allow" ? toolResult(m.id!, { allowed: [], notes: ["it could not be noted for later (access denied)"] }) : answer(m));
    const client = new DesktopEngineClient(t, ROOT, fakeHost());
    await client.openProject("Cut.toma");
    await expect(client.allowEffects("Cut.toma")).rejects.toThrow(/couldn’t save.*access denied/);
  });

  it("exports media at a whole path inside the workspace (only outside is refused)", async () => {
    const exportEngine = vi.fn(async (): Promise<FakeTransport> => {
      throw new Error("export engine started");
    });
    const client = new DesktopEngineClient(withProject(`${ROOT}/media/a.mp4`), ROOT, fakeHost(), exportEngine);
    const p = await client.openProject("Cut.toma");
    expect(p.media[0]!.status).toBe("ready");
    await expect(client.exportVideo("Cut.toma")).rejects.toThrow("export engine started");
    expect(exportEngine).toHaveBeenCalled();
  });

  /** withProject, plus a media_import that links `hash` at the path it's given. */
  function relinking(path: string, hash = "m".repeat(64)) {
    const t = withProject(path);
    const responder = t.responder!;
    const imports: string[] = [];
    t.responder = (m) => {
      const p = m.params as { name?: string; arguments?: { path?: string } } | undefined;
      if (p?.name !== "media_import") return responder(m);
      imports.push(p.arguments!.path!);
      return toolResult(m.id!, { hash, name: p.arguments!.path!.split("/").pop(), path: p.arguments!.path, bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } });
    };
    return { t, imports };
  }

  it("Copy into workspace copies the outside file in and relinks the same media there", async () => {
    const ensureInWorkspace = vi.fn(async () => "media/a.mp4");
    const { t, imports } = relinking("D:/Footage/a.mp4");
    const client = new DesktopEngineClient(t, ROOT, fakeHost({ ensureInWorkspace }));
    // It previews (the host allowed that file), but export can't read it: Copy into workspace is still offered.
    expect((await client.openProject("Cut.toma")).media[0]).toMatchObject({ status: "ready", outside: true });
    const fixed = await client.copyMediaIn("Cut.toma", "m".repeat(64));
    expect(ensureInWorkspace).toHaveBeenCalledWith(ROOT, "D:/Footage/a.mp4");
    expect(imports).toEqual(["media/a.mp4"]);
    expect(fixed).toMatchObject({ id: "m".repeat(64), status: "ready", url: `asset://${ROOT}/media/a.mp4` });
  });

  it("Locate relinks to the chosen file, and refuses one with other contents", async () => {
    const same = relinking("media/a.mp4");
    const client = new DesktopEngineClient(same.t, ROOT, fakeHost({ pickMedia: async () => ["/elsewhere/a-moved.mp4"] }));
    await client.openProject("Cut.toma");
    expect(await client.locateMedia("Cut.toma", "m".repeat(64))).toMatchObject({ status: "ready" });
    expect(same.imports).toEqual(["media/a-moved.mp4"]);

    const cancelled = new DesktopEngineClient(relinking("media/a.mp4").t, ROOT, fakeHost({ pickMedia: async () => [] }));
    await cancelled.openProject("Cut.toma");
    expect(await cancelled.locateMedia("Cut.toma", "m".repeat(64))).toBeNull();

    const other = new DesktopEngineClient(relinking("media/a.mp4", "o".repeat(64)).t, ROOT, fakeHost({ pickMedia: async () => ["/elsewhere/b.mp4"] }));
    await other.openProject("Cut.toma");
    // Other contents: the engine added it as new media; the missing one is left as it was.
    expect(await other.locateMedia("Cut.toma", "m".repeat(64))).toMatchObject({ id: "o".repeat(64) });
    expect((await other.openProject("Cut.toma")).media.find((m) => m.id === "m".repeat(64))).toBeDefined();
  });

  it("refuses a missing original by name before starting an export engine", async () => {
    const t = engine();
    const responder = t.responder!;
    t.responder = (m) => {
      const name = (m.params as { name?: string } | undefined)?.name;
      if (name === "project_status")
        return toolResult(m.id!, {
          contract: ENGINE_CONTRACT,
          revision: 1,
          head_revision: 1,
          state_hash: "1",
          state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [{ id: "v", media: "m".repeat(64), stream: "video", track: 0, start: "0", source_in: "0", duration: "1" }] } },
          media: [{ hash: "m".repeat(64), name: "a.mp4", path: "media/a.mp4", bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
          branches: [{ name: "main", tip: 1, can_undo: false, can_redo: false }],
        });
      return responder(m);
    };
    // The original was moved after the project was opened.
    const os = fakeHost({ fileOnDisk: vi.fn(async () => true) });
    const exportEngine = vi.fn(async () => engine());
    const client = new DesktopEngineClient(t, ROOT, os, exportEngine);
    await client.openProject("Cut.toma");
    vi.mocked(os.fileOnDisk).mockResolvedValue(false);
    await expect(client.exportVideo("Cut.toma")).rejects.toMatchObject({ code: "media", own: true, message: expect.stringMatching(/^a\.mp4 is missing, so it can’t be exported\. Put it back at .*a\.mp4/) });
    expect(os.fileOnDisk).toHaveBeenCalledWith(`${ROOT}/media/a.mp4`);
    expect(exportEngine).not.toHaveBeenCalled();
    // Another file under its name isn't missing: that is what is said.
    vi.mocked(os.fileOnDisk).mockResolvedValue(2);
    await expect(client.exportVideo("Cut.toma")).rejects.toMatchObject({ own: true, message: expect.stringMatching(/^a\.mp4 can’t be exported: another file has taken its place at .*a\.mp4\. Put the original back/) });
    // What the host can't tell about counts for neither side when a project's folder is worked out.
    const finds = async (said: number | boolean) => (vi.mocked(os.fileOnDisk).mockResolvedValue(said), client.mediaFound("Cut.toma"));
    const it_ = "m".repeat(64);
    expect(await finds(1)).toEqual({ found: new Set([it_]), maybe: new Set(), all: true });
    expect(await finds(true)).toEqual({ found: new Set(), maybe: new Set([it_]), all: true });
    expect(await finds(2)).toEqual({ found: new Set(), maybe: new Set(), all: false });
  });

  it("makes exports/ and picks a free name before rendering, so an earlier export is never replaced", async () => {
    const os = fakeHost({ prepareExport: vi.fn(async () => "exports/Cut-1.mp4") });
    const render = vi.spyOn(EngineClient.prototype, "exportVideo").mockResolvedValue({} as ExportResult);
    await new DesktopEngineClient(engine(), ROOT, os).exportVideo("cuts/Cut.toma");
    expect(os.prepareExport).toHaveBeenCalledWith(ROOT, "exports", "Cut.mp4");
    expect(render).toHaveBeenCalledWith("cuts/Cut.toma", { output: "exports/Cut-1.mp4" });
    render.mockRestore();
  });

  it("makes exports/ for an editable copy and keeps the typed folder name, so the engine refuses one that exists (20)", async () => {
    const os = fakeHost({ prepareExport: vi.fn(async () => "exports/Hand off-1") });
    const copy = vi.spyOn(EngineClient.prototype, "exportProject").mockResolvedValue({ path: "", bytes: 0 });
    const options = { signal: new AbortController().signal };
    await new DesktopEngineClient(engine(), ROOT, os).exportProject("cuts/Cut.toma", "Hand off", options);
    expect(os.prepareExport).toHaveBeenCalledWith(ROOT, "exports", "Hand off");
    expect(copy).toHaveBeenCalledWith("cuts/Cut.toma", "Hand off", options);
    copy.mockRestore();
  });

  it("exports under the typed name, made safe, and falls back to the project's (20 review)", async () => {
    const os = fakeHost();
    const render = vi.spyOn(EngineClient.prototype, "exportVideo").mockResolvedValue({} as ExportResult);
    const client = new DesktopEngineClient(engine(), ROOT, os);
    await client.exportVideo("cuts/Cut.toma", { name: "Cut one.mp4" });
    expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", "Cut one.mp4");
    expect(render).toHaveBeenLastCalledWith("cuts/Cut.toma", { output: "exports/Cut one.mp4" });
    await client.exportVideo("cuts/Cut.toma", { name: "..\\..\\evil" });
    expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", "evil.mp4");
    await client.exportVideo("cuts/Cut.toma", { name: "CON" });
    expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", "_CON.mp4");
    for (const [typed, file] of [["CON.final", "_CON.final.mp4"], ["aux.cut.mp4", "_aux.cut.mp4"], ["com1.take2", "_com1.take2.mp4"], ["Conference", "Conference.mp4"]] as const) {
      await client.exportVideo("cuts/Cut.toma", { name: typed });
      expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", file);
    }
    await client.exportVideo("cuts/Cut.toma", { name: "a:b?.mp4" });
    expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", "a_b_.mp4");
    await client.exportVideo("cuts/Cut.toma", { name: "..\\" });
    expect(os.prepareExport).toHaveBeenLastCalledWith(ROOT, "exports", "Cut.mp4");
    render.mockRestore();
  });
});
