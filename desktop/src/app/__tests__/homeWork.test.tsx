import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ExportProgress, ExportResult, ProjectCopyResult } from "../../adapter/client";
import { EngineError } from "../../adapter/engine/mcp";
import { FixtureClient } from "../../adapter/fixtureClient";
import { Home } from "../../features/home/Home";
import { createEditorStore, StoreContext, useEditor } from "../../state/store";
import { EditorShell } from "../EditorShell";

vi.setConfig({ testTimeout: 30_000 });
beforeEach(() => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(900);
  vi.spyOn(console, "warn").mockImplementation(() => {});
  return () => vi.restoreAllMocks();
});

/** An export or a copy that runs until the test ends it, or Cancel does. */
class WorkClient extends FixtureClient {
  progress!: (p: ExportProgress) => void;
  finish!: (r: unknown) => void;
  fail!: (e: Error) => void;
  private run(options?: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void }) {
    this.progress = options!.onProgress!;
    return new Promise<never>((resolve, reject) => {
      this.finish = resolve as (r: unknown) => void;
      this.fail = reject;
      options?.signal?.addEventListener("abort", () => reject(new EngineError("cancelled", "cancelled")));
    });
  }
  override exportVideo: FixtureClient["exportVideo"] = (_id, options) => this.run(options);
  override exportProject: FixtureClient["exportProject"] = (_id, _folder, options) => this.run(options);
}

const Screens = () => (useEditor((s) => s.screen) === "home" ? <Home /> : <EditorShell />);

/** Work started in First walkthrough, then Home. */
async function setup(kind: "copy" | "video") {
  const client = new WorkClient();
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Screens />
    </StoreContext.Provider>,
  );
  let run!: Promise<unknown>;
  act(() => void (run = kind === "copy" ? store.getState().copyProject("Hand off") : store.getState().exportVideo()));
  await act(async () => store.getState().goHome());
  expect(screen.getByRole("heading", { name: "Start a project" })).toBeInTheDocument();
  const end = (f: () => void) => act(async () => (f(), void (await run)));
  return { client, store, end, run: () => act(async () => void (await run)), user: userEvent.setup({ delay: null }) };
}
const COPY: ProjectCopyResult = { path: "D:/Work/exports/Hand off", bytes: 5e6 };
const VIDEO: ExportResult = { path: "D:/Work/exports/Cut.mp4", fileName: "Cut.mp4", relativePath: "exports/Cut.mp4", frames: 300, seconds: 10, width: 1920, height: 1080, elapsedMs: 4000, warnings: [] };

describe("an export or copy seen from Home (20 review)", () => {
  it.each([
    ["copy", "Copying First walkthrough.", "Editable copy", "Copy cancelled. Nothing was saved."],
    ["video", "Exporting First walkthrough.", "Export", "Export cancelled. Nothing was saved."],
  ] as const)("shows a running %s with its percent, and Cancel stops it", async (kind, text, bar, cancelled) => {
    const { client, store, run, user } = await setup(kind);
    expect(screen.getByText(text)).toBeInTheDocument();
    act(() => client.progress({ percent: 41, stage: "copying media" }));
    expect(screen.getByTestId("export-progress")).toHaveTextContent("Copying media · 41%");
    expect(screen.getByRole("progressbar", { name: bar })).toHaveAttribute("aria-valuenow", "41");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await run();
    expect(screen.getByRole("status")).toHaveTextContent(cancelled);
    expect(screen.queryByRole("progressbar")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Dismiss status" }));
    expect(screen.queryByText(cancelled)).toBeNull();
    expect(store.getState().toast).toBeNull();
  });

  const lacks = Object.assign(new EngineError("not_found", "…"), { originals: [{ assetId: "m-product", changed: false }] });
  it.each([
    ["copy", "fails", lacks, "alert", "Couldn't make the editable copy of First walkthrough. Original media is missing: product.mp4."],
    ["video", "fails", new EngineError("engine_exited", "gone"), "alert", "First walkthrough: The export stopped before it finished. Nothing was saved. Export again to try once more."],
    ["copy", "is done", COPY, "status", "Made an editable copy of First walkthrough: Hand off."],
    ["video", "is done", VIDEO, "status", "Exported Cut.mp4."],
  ] as const)("says there when a %s %s, and still in the next project, until it has faded there", async (kind, _how, result, role, text) => {
    const { client, store, end } = await setup(kind);
    await end(() => (result instanceof Error ? client.fail(result) : client.finish(result)));
    expect(screen.getByRole(role)).toHaveTextContent(text);
    await act(() => store.getState().openProject("p-launch"));
    expect(screen.queryByRole("heading", { name: "Start a project" })).toBeNull();
    expect(screen.getByTestId("action-status")).toHaveTextContent(text);
    // The live refresh's own status doesn't take its place, and once it has faded it's gone for good.
    expect(store.getState().toast).toMatchObject({ keep: true });
    act(() => store.getState().dismissToast());
    await act(async () => store.getState().goHome());
    expect(screen.queryByText(text)).toBeNull();
  });

  it("keeps an outcome that lands while the next project is opening", async () => {
    const { client, store, end } = await setup("copy");
    const opening = store.getState().openProject("p-launch");
    await end(() => client.finish(COPY));
    await act(() => opening);
    expect(screen.getByTestId("action-status")).toHaveTextContent("Made an editable copy of First walkthrough: Hand off.");
  });

  it("points to Export only on the project it's from: Home names the files instead", async () => {
    const { client, store, end } = await setup("copy");
    await act(() => store.getState().openProject("p-walkthrough"));
    expect(screen.getByTestId("action-status")).toHaveTextContent("Copying First walkthrough. Later edits won't be included.");
    await end(() => client.fail(lacks));
    expect(screen.getByTestId("action-status")).toHaveTextContent("Original media is missing. Open Export to find it.");
    await act(async () => store.getState().goHome());
    expect(screen.getByRole("alert")).toHaveTextContent("Original media is missing: product.mp4.");
  });

  it("leaves an edit's status and its Undo in the editor", async () => {
    const { store, client, end } = await setup("copy");
    await end(() => client.finish(COPY));
    act(() => store.getState().dismissToast());
    await act(() => store.getState().openProject("p-walkthrough"));
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    await act(async () => store.getState().goHome());
    expect(within(document.body).queryByText("Deleted street.mov")).toBeNull();
  });

  it("keeps the copy's status, then its outcome, when an edit left behind in the editor lands on Home (review)", async () => {
    const client = new WorkClient();
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Screens />
      </StoreContext.Provider>,
    );
    // An edit whose answer comes only after the user has left.
    const apply = client.applyEdit.bind(client);
    let land!: () => void;
    const held = new Promise<void>((r) => (land = r));
    vi.spyOn(client, "applyEdit").mockImplementation(async (...a) => (await held, apply(...a)));
    let copy!: Promise<void>;
    let edit!: Promise<boolean>;
    act(() => {
      copy = store.getState().copyProject("Hand off");
      edit = store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov");
    });
    await act(async () => store.getState().goHome());
    await act(async () => (land(), void (await edit)));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(false);
    expect(screen.getByText("Copying First walkthrough.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    await act(async () => (client.finish(COPY), void (await copy)));
    act(() => store.getState().notify("Late news."));
    expect(screen.getByRole("status")).toHaveTextContent("Made an editable copy of First walkthrough: Hand off.");
  });
});
