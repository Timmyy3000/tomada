import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ImportResult } from "../../../adapter/client";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { MediaAsset } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Home } from "../Home";

// The desktop window's drag-drop handler: Home must hear OS drops itself (UX task 02).
let deliver: ((e: { payload: unknown }) => void) | null = null;
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (cb: (e: { payload: unknown }) => void) => {
      deliver = cb;
      // As Tauri's: it takes away its own listener, never one registered after it (StrictMode mounts Home's twice).
      return () => {
        if (deliver === cb) deliver = null;
      };
    },
  }),
}));

const asset = (id: string, name: string): MediaAsset => ({ id, name, kind: "video", duration: 120, hasAudio: true, status: "ready", addedAt: 0 });

class DropClient extends FixtureClient {
  names: string[] = [];
  override async createProject(opts: { name: string; folder: string }) {
    this.names.push(opts.name);
    if (opts.name === "beach") throw new Error('"beach.toma" already exists; pass overwrite to replace it');
    return super.createProject(opts);
  }
  async importDroppedPaths(_id: string, paths: string[]): Promise<ImportResult> {
    return { imported: paths.map((p, i) => asset(`m-os-${i}`, p.split(/[\\/]/).pop()!)), rejected: [] };
  }
}

const win = window as unknown as Record<string, unknown>;
beforeEach(() => (win.__TAURI_INTERNALS__ = {}));
afterEach(() => delete win.__TAURI_INTERNALS__);

async function renderHome(client: FixtureClient) {
  const store = createEditorStore(client);
  await store.getState().loadHome();
  render(
    <StoreContext.Provider value={store}>
      <Home />
    </StoreContext.Provider>,
  );
  await waitFor(() => expect(deliver).not.toBeNull());
  const drop = (paths: string[]) =>
    act(() => {
      deliver!({ payload: { type: "enter", paths, position: { x: 10, y: 10 } } });
      deliver!({ payload: { type: "drop", paths, position: { x: 10, y: 10 } } });
    });
  return { store, drop };
}

describe("OS file drops on Home (desktop app)", () => {
  it("footage starts a project named after it, never replacing one, with the clip on the timeline", async () => {
    const client = new DropClient();
    const { store, drop } = await renderHome(client);
    drop(["C:\\Users\\me\\Videos\\beach.mov"]);
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    expect(client.names).toEqual(["beach", "beach 2"]);
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.assetId === "m-os-0" && c.start === 0)).toBe(true));
  });

  it("several files become one project with all of them on the timeline, one after another as chosen", async () => {
    const client = new DropClient();
    const { store, drop } = await renderHome(client);
    drop(["C:\\clips\\two.mov", "C:\\clips\\one.mov", "C:\\clips\\three.mov"]);
    await waitFor(() => expect(store.getState().busy).toBeNull());
    expect(client.names).toEqual(["two"]);
    const { sequence, media } = store.getState().project!;
    const picture = sequence.clips.filter((c) => sequence.tracks.find((t) => t.id === c.trackId)!.role === "video");
    expect(picture.map((c) => [media.find((m) => m.id === c.assetId)!.name, c.start])).toEqual([["two.mov", 0], ["one.mov", 120], ["three.mov", 240]]);
    // One step to take back.
    await act(() => store.getState().undo().then(() => {}));
    expect(store.getState().project!.sequence.clips).toEqual([]);
  });

  it("a second drop while the first is still creating is ignored: no empty extra project", async () => {
    const client = new DropClient();
    const { store, drop } = await renderHome(client);
    drop(["C:\\clips\\one.mov"]);
    drop(["C:\\clips\\two.mov"]);
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    await waitFor(() => expect(store.getState().busy).toBeNull());
    expect(client.names).toEqual(["one"]);
    expect(store.getState().project!.name).toBe("one");
  });

  it("opening a Recent project while a drop is still creating one waits: exactly one project, Home dimmed meanwhile", async () => {
    const client = new DropClient();
    const { store, drop } = await renderHome(client);
    const open = vi.spyOn(client, "openProject");
    const recent = store.getState().recents[0]!;
    drop(["C:\\clips\\one.mov"]);
    expect(store.getState().busy).toMatch(/^Importing/);
    expect(document.querySelector('section[aria-labelledby="recent-heading"]')).toHaveAttribute("inert");
    await act(async () => {
      await store.getState().openProject(recent.id);
      await store.getState().createFromFiles([new File(["x"], "two.mp4", { type: "video/mp4" })]);
    });
    await waitFor(() => expect(store.getState().busy).toBeNull());
    expect(open).not.toHaveBeenCalled();
    expect(client.names).toEqual(["one"]);
    expect(store.getState().project!.name).toBe("one");
  });

  it.each([
    ["C:\\clips\\Interview: take 2.mov", "Interview take 2"],
    ["C:\\clips\\Take 1: what? \"best\".mov", "Take 1 what best"],
    ["C:\\clips\\???.mov", "Untitled"],
  ])("characters a project name can't hold become spaces: %s starts %s", async (path, name) => {
    const client = new DropClient();
    const { store, drop } = await renderHome(client);
    drop([path]);
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    expect(client.names).toEqual([name]);
  });

  it("a .toma file opens the matching recent project, and anything else says why", async () => {
    const client = new FixtureClient();
    const { store, drop } = await renderHome(client);
    drop(["C:\\nowhere\\Unknown.toma"]);
    expect(await screen.findByText(/^Opening \.toma files needs the Tomada engine\./)).toBeInTheDocument();
    drop(["C:\\notes.txt"]);
    expect(await screen.findByText(/None of these files can be imported/)).toBeInTheDocument();
    const recent = store.getState().recents[0]!;
    drop([recent.path]);
    await waitFor(() => expect(store.getState().project?.id).toBe(recent.id));
  });
});
