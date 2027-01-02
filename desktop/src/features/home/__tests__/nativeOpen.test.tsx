import { ENGINE_CONTRACT } from "../../../adapter/engine/engineClient";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DesktopEngineClient } from "../../../adapter/desktop";
import { FakeTransport, initResult, toolResult } from "../../../adapter/engine/__tests__/fakeTransport";
import type { EngineClip, EngineMedia, EngineOp, EngineStatus } from "../../../adapter/engine/wire";
import { ensureInWorkspace, type Host } from "../../../adapter/host/host";
import { createEditorStore, FIRST_KEY, StoreContext } from "../../../state/store";
import { ExportHost } from "../../export/ExportDialog";
import { Home } from "../Home";

/*
 * Home's file buttons in the desktop app: the real DesktopEngineClient over an engine faked at the MCP line level and a
 * host whose dialogs answer what the test says. The browser's file inputs give no paths there, so using one is a bug.
 */

let deliver: ((e: { payload: unknown }) => void) | null = null;
vi.mock("@tauri-apps/api/webview", () => ({
  // Unlistening takes away its own listener, as Tauri's does, never one registered after it (StrictMode mounts Home's twice).
  getCurrentWebview: () => ({ onDragDropEvent: async (cb: (e: { payload: unknown }) => void) => ((deliver = cb), () => void (deliver === cb && (deliver = null))) }),
}));

const ROOT = "C:\\Users\\ana\\Documents\\Tomada";

/** Projects by engine path; opening one that isn't here answers as the engine does. */
function fakeEngine(projects: Record<string, "ok" | "corrupt" | "newer_format">) {
  const t = new FakeTransport();
  const media: EngineMedia[] = [];
  let clips: EngineClip[] = [];
  let head = 0;
  const created: string[] = [];
  const status = (): EngineStatus => ({
    contract: ENGINE_CONTRACT,
    revision: head,
    head_revision: head,
    state_hash: String(head),
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips } },
    media,
    branches: [{ name: "main", tip: head, can_undo: head > 0, can_redo: false }],
  });
  t.responder = (m) => {
    const id = m.id!;
    if (m.method === "initialize") return initResult(id);
    const a = (m.params?.arguments ?? {}) as Record<string, unknown>;
    const refuse = (code: string, message: string) => toolResult(id, { error: { code, message } }, true);
    switch (m.params?.name) {
      case "project_create":
        created.push(a.project as string);
        projects[a.project as string] = "ok";
        return toolResult(id, status());
      case "project_status": {
        const how = projects[a.project as string];
        if (how === "ok") return toolResult(id, status());
        return how === "corrupt" ? refuse("corrupt", "not a .toma project file") : how === "newer_format" ? refuse("newer_format", "written by contract 9.0.0") : refuse("not_found", `"${String(a.project)}" does not exist`);
      }
      case "media_import": {
        const file: EngineMedia = { hash: String(media.length + 1).repeat(64), name: (a.path as string).split("/").pop()!, path: a.path as string, bytes: 1, video: { width: 320, height: 240, frame_rate: "30", frames: 120, start: "0", end: "4", codec: "h264" } };
        media.push(file);
        return toolResult(id, file);
      }
      case "edit_apply":
        for (const o of a.ops as EngineOp[]) if (o.op === "add_clip") clips = [...clips, { id: o.id, media: o.media, stream: o.stream, track: o.track, start: o.start, source_in: o.source_in, duration: o.duration }];
        head++;
        return toolResult(id, { revision: head, parent: head - 1, state_hash: String(head), retried: false });
      case "render_range":
        // The engine names what it wrote in Windows' long form.
        return toolResult(id, { path: `\\\\?\\${ROOT}\\${String(a.output).replace(/\//g, "\\")}`, frame_rate: "30", first_frame: 0, end_frame: 60, width: 1920, height: 1080, warnings: [] });
      default:
        return refuse("invalid_request", `unknown tool ${String(m.params?.name)}`);
    }
  };
  return { t, created, media };
}

async function home(projects: Record<string, "ok" | "corrupt" | "newer_format"> = {}, intent: "open" | { path: string } | null = null) {
  const engine = fakeEngine(projects);
  const os = {
    pickMedia: vi.fn(async (): Promise<string[]> => []),
    pickProject: vi.fn(async (): Promise<string | null> => null),
    pickProjects: vi.fn(async (): Promise<string[]> => []),
    lookAtProject: async () => true,
    allowFootage: async () => {},
    projectsDone: async () => {},
    showWorkspace: vi.fn(async () => {}),
    reviewLook: async (film: string) => ({ folder: `${film}.review`, stamp: null, text: null, answers: {} }),
    reviewWrite: async () => null,
    reviewPicture: async () => {},
    revealPath: vi.fn(async (_path: string) => {}),
    playVideo: vi.fn(async (_path: string) => {}),
    listProjects: vi.fn(async () => Object.keys(projects).filter((p) => !p.includes("/"))),
    // Outside files are copied into media/, inside ones used where they are, as the host does.
    ensureInWorkspace: vi.fn(async (root: string, abs: string) => (abs.startsWith(root) ? abs.slice(root.length + 1).replace(/\\/g, "/") : `media/${abs.split("\\").pop()}`)) as typeof ensureInWorkspace,
    resolveInWorkspace: (root: string, rel: string) => `${root}\\${rel.replace(/\//g, "\\")}`,
    fileUrl: (abs: string) => `asset://${abs}`,
    fileOnDisk: async () => true,
    outsideMedia: async () => [],
    answerOutsideMedia: async () => null,
    reportProjects: async () => {},
    prepareExport: async (_r: string, d: string, n: string) => `${d}/${n}`,
    removeExportScraps: async () => {},
  } satisfies Partial<Host>;
  const noAgent = () => Promise.reject(new Error("no agent here"));
  const store = createEditorStore(new DesktopEngineClient(engine.t, ROOT, os, undefined, noAgent));
  await store.getState().loadHome();
  if (intent) store.setState({ homeIntent: intent });
  const input = vi.spyOn(HTMLInputElement.prototype, "click");
  const user = userEvent.setup({ delay: null });
  render(
    <StoreContext.Provider value={store}>
      <Home />
    </StoreContext.Provider>,
  );
  await waitFor(() => expect(deliver).not.toBeNull());
  return { store, os, engine, user, input, s: () => store.getState() };
}

const win = window as unknown as Record<string, unknown>;
beforeEach(() => {
  win.__TAURI_INTERNALS__ = {};
  localStorage.setItem(FIRST_KEY, "skipped");
});
afterEach(() => {
  delete win.__TAURI_INTERNALS__;
  vi.restoreAllMocks();
});

const openButton = () => screen.getByRole("button", { name: "Open project" });
const filesButton = () => screen.getByRole("button", { name: "Choose files" });

describe("Choose files in the desktop app", () => {
  it("asks natively, copies in what is outside, and starts a project with it, as a drop does", async () => {
    const { s, os, engine, user, input } = await home();
    os.pickMedia.mockResolvedValue(["D:\\Camera\\beach.mov"]);
    await user.click(filesButton());
    await waitFor(() => expect(s().screen).toBe("editor"));
    expect(engine.created).toEqual(["beach.toma"]);
    await waitFor(() => expect(s().project!.sequence.clips).toHaveLength(1));
    expect(engine.media.map((m) => m.path)).toEqual(["media/beach.mov"]);
    expect(input).not.toHaveBeenCalled();
  });

  it("does nothing when cancelled", async () => {
    const { s, os, engine, user, input } = await home();
    await user.click(filesButton());
    expect(os.pickMedia).toHaveBeenCalledTimes(1);
    expect(s()).toMatchObject({ screen: "home", busy: null, homeError: null });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(engine.created).toEqual([]);
    expect(input).not.toHaveBeenCalled();
  });
});

describe("Open project in the desktop app", () => {
  it.each([
    ["the button", (user: ReturnType<typeof userEvent.setup>) => user.click(openButton())],
    ["Ctrl+O", async () => void fireEvent.keyDown(window, { key: "o", ctrlKey: true })],
  ])("%s asks natively and opens a copy in a subfolder, which Recent then lists", async (_how, ask) => {
    const { s, os, user, input } = await home({ "exports/Cut/Cut.toma": "ok" });
    expect(s().recents).toEqual([]); // the workspace scan sees only its top level
    os.pickProject.mockResolvedValue(`${ROOT}\\exports\\Cut\\Cut.toma`);
    await ask(user);
    await waitFor(() => expect(s().screen).toBe("editor"));
    expect(s().project!.id).toBe("exports/Cut/Cut.toma");
    await s().loadHome();
    expect(s().recents.map((r) => r.id)).toEqual(["exports/Cut/Cut.toma"]);
    expect(input).not.toHaveBeenCalled();
  });

  it("File → Open project… asks over the project, which stays as it is when that is cancelled", async () => {
    const { s, os } = await home({ "cut.toma": "ok", "other.toma": "ok" });
    await act(() => s().openProject("cut.toma"));
    act(() => s().seek(3));
    const before = s();
    os.pickProject.mockResolvedValueOnce(null as never);
    await act(() => s().chooseProject());
    expect(os.pickProject).toHaveBeenCalledTimes(1);
    expect(s()).toBe(before);
    // Nor when the file can't be: that is said.
    os.pickProject.mockRejectedValueOnce(new Error("That isn’t a file on this computer."));
    await act(() => s().chooseProject());
    expect([s().screen, s().project!.id, s().toast?.text]).toEqual(["editor", "cut.toma", "That isn’t a file on this computer."]);
  });

  it("opens the project chosen in the editor through Home", async () => {
    const { s, input } = await home({ "cut.toma": "ok" }, { path: `${ROOT}\\cut.toma` });
    await waitFor(() => expect(s().screen).toBe("editor"));
    expect([s().project!.id, s().homeIntent]).toEqual(["cut.toma", null]);
    expect(input).not.toHaveBeenCalled();
  });

  it("opens a listed project as its own card does, however the path is written, with the chats it had", async () => {
    const { s, os, user } = await home({ "cut.toma": "ok" });
    await act(() => s().openProject("cut.toma"));
    act(() => s().setDraft("half a thought"));
    act(() => s().goHome());
    os.pickProject.mockResolvedValue("c:/users/ANA/documents/tomada/CUT.toma");
    await user.click(openButton());
    await waitFor(() => expect(s().screen).toBe("editor"));
    expect(s().project!.id).toBe("cut.toma");
    expect(s().chats[0]!.draft).toBe("half a thought");
  });

  it("does nothing when cancelled, and asks one at a time", async () => {
    const { s, os } = await home();
    let answer: (p: string | null) => void = () => {};
    os.pickProject.mockImplementation(() => new Promise((r) => (answer = r)));
    fireEvent.keyDown(window, { key: "o", ctrlKey: true });
    fireEvent.keyDown(window, { key: "o", ctrlKey: true });
    expect(os.pickProject).toHaveBeenCalledTimes(1);
    await act(async () => answer(null));
    expect(s()).toMatchObject({ screen: "home", homeError: null });
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.keyDown(window, { key: "o", ctrlKey: true });
    expect(os.pickProject).toHaveBeenCalledTimes(2);
  });

  it("refuses one in the workspace of older builds, whose name only starts the same, and shows the new folder", async () => {
    const { os, engine, user } = await home();
    os.pickProject.mockResolvedValue("C:\\Users\\ana\\Documents\\Tomada Test\\Cut.toma");
    await user.click(openButton());
    expect(await screen.findByRole("alert")).toHaveTextContent(`Cut.toma is outside your Tomada workspace, so Tomada can’t open it. Move its folder, with the media in it, into ${ROOT}, then open it from there.`);
    expect(ROOT).toBe("C:\\Users\\ana\\Documents\\Tomada");
    expect(engine.t.sent.some((m) => m.params?.name === "project_status")).toBe(false);
    await user.click(screen.getByRole("button", { name: "Show folder" }));
    expect(os.showWorkspace).toHaveBeenCalledTimes(1);
  });

  it("refuses one outside the workspace without asking the engine, says where it goes, and shows that folder", async () => {
    const { s, os, engine, user } = await home();
    os.pickProject.mockResolvedValue("D:\\Old work\\Teaser\\Teaser.toma");
    await user.click(openButton());
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(`Teaser.toma is outside your Tomada workspace, so Tomada can’t open it. Move its folder, with the media in it, into ${ROOT}, then open it from there.`);
    expect(engine.t.sent.some((m) => m.params?.name === "project_status")).toBe(false);
    expect(os.ensureInWorkspace).not.toHaveBeenCalled(); // nor copied in
    expect(s().screen).toBe("home");
    await user.click(screen.getByRole("button", { name: "Show folder" }));
    expect(os.showWorkspace).toHaveBeenCalledTimes(1);
    // The offer goes with its message.
    os.showWorkspace.mockRejectedValue("no");
    await user.click(screen.getByRole("button", { name: "Show folder" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(`The folder didn’t open. It’s ${ROOT}.`));
    expect(screen.queryByRole("button", { name: "Show folder" })).toBeNull();
  });

  it("isn't fooled by a folder whose name only starts like the workspace's", async () => {
    const { os, user } = await home();
    os.pickProject.mockResolvedValue(`${ROOT} old\\cut.toma`);
    await user.click(openButton());
    expect(await screen.findByRole("alert")).toHaveTextContent("is outside your Tomada workspace");
  });

  it.each([
    ["corrupt", "Tomada can’t read notes.toma. It isn’t a Tomada project, or it’s damaged."],
    ["newer_format", "This project was saved by a newer Tomada. Update to open it."],
  ] as const)("says plainly what is wrong with a %s file", async (how, text) => {
    const { s, os, user } = await home({ "old/notes.toma": how });
    os.pickProject.mockResolvedValue(`${ROOT}\\old\\notes.toma`);
    await user.click(openButton());
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(s()).toMatchObject({ screen: "home", busy: null });
  });

  it("a dropped project takes the same way", async () => {
    const { s } = await home({ "exports/Cut/Cut.toma": "ok" });
    const drop = (path: string) => act(() => deliver!({ payload: { type: "drop", paths: [path], position: { x: 1, y: 1 } } }));
    drop("D:\\elsewhere\\x.toma");
    expect(await screen.findByRole("alert")).toHaveTextContent("is outside your Tomada workspace");
    drop(`${ROOT}\\exports\\Cut\\Cut.toma`);
    await waitFor(() => expect(s().project?.id).toBe("exports/Cut/Cut.toma"));
  });
});

describe("Getting to files in the desktop app", () => {
  it("Recent says where the projects really are, and Show in folder selects the project's file", async () => {
    const { os, user } = await home({ "cut.toma": "ok" });
    expect(screen.getByText(ROOT)).toBeInTheDocument();
    expect(screen.queryByText("Videos › Tomada projects")).toBeNull();
    const reveal = async () => {
      await user.click(screen.getByRole("button", { name: "More for cut" }));
      await user.click(screen.getByRole("menuitem", { name: "Show in folder" }));
    };
    await reveal();
    expect(os.revealPath.mock.calls).toEqual([[`${ROOT}\\cut.toma`]]);
    expect(screen.queryByRole("alert")).toBeNull();
    os.revealPath.mockRejectedValue("not found");
    await reveal();
    expect(await screen.findByRole("alert")).toHaveTextContent("Windows couldn’t show cut. It may have been moved or deleted.");
  });

  it("an exported video plays, and shows in its folder, from the Export dialog", async () => {
    const { s, os, store, user } = await home();
    os.pickMedia.mockResolvedValue(["D:\\Camera\\beach & sea, 1.mov"]);
    await user.click(filesButton());
    await waitFor(() => expect(s().project?.sequence.clips).toHaveLength(1));
    render(
      <StoreContext.Provider value={store}>
        <ExportHost />
      </StoreContext.Provider>,
    );
    act(() => s().openExport());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    const file = `${ROOT}\\exports\\beach & sea, 1.mp4`;
    await user.click(await screen.findByRole("button", { name: "Play video" }));
    expect(os.playVideo.mock.calls).toEqual([[file]]);
    await user.click(screen.getByRole("button", { name: "Show in folder" }));
    expect(os.revealPath.mock.calls).toEqual([[file]]);
    expect(screen.queryByRole("alert")).toBeNull();
    // Gone since: either button says so, and a try that works takes it back.
    os.playVideo.mockRejectedValueOnce("not found");
    os.revealPath.mockRejectedValueOnce("not found");
    for (const name of ["Play video", "Show in folder"]) {
      await user.click(screen.getByRole("button", { name }));
      expect(await screen.findByRole("alert")).toHaveTextContent("Windows couldn’t open it. It may have been moved or deleted.");
      await user.click(screen.getByRole("button", { name }));
      expect(screen.queryByRole("alert")).toBeNull();
    }
  });
});
