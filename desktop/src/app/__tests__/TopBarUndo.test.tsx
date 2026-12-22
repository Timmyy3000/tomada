import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EditorShell } from "../EditorShell";

vi.setConfig({ testTimeout: 30_000 });

describe("Undo in the editor top bar (decision 0037)", () => {
  it("sits in the top bar after the project's name, with Redo beside it, is disabled until there is an edit, and undoes it", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>,
    );
    const top = screen.getByRole("banner");
    const undo = within(top).getByRole("button", { name: "Undo" });
    expect(undo).toHaveAttribute("title", "Undo  Ctrl+Z");
    expect(undo).toBeDisabled();
    // Before the save state, whose words change length, so the buttons stay where they are.
    const redo = within(top).getByRole("button", { name: "Redo" });
    expect(undo.nextElementSibling).toBe(redo);
    expect(redo.nextElementSibling).toBe(within(top).getByText(/Not saved to disk|Saved/).closest("[role=status]"));
    expect(redo).toBeDisabled();
    // The timeline toolbar no longer carries it.
    expect(within(screen.getByRole("toolbar", { name: "Timeline tools" })).queryByRole("button", { name: "Undo" })).toBeNull();

    const before = store.getState().project!.sequence.clips.length;
    act(() => store.getState().selectClips(["c-beach"]));
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete selection" })));
    expect(store.getState().project!.sequence.clips.length).toBeLessThan(before);
    expect(undo).toBeEnabled();
    await act(async () => fireEvent.click(undo));
    expect(store.getState().project!.sequence.clips.length).toBe(before);
    await act(async () => fireEvent.click(redo));
    expect(store.getState().project!.sequence.clips.length).toBeLessThan(before);
  });

  it("names the edit Undo would take back when the client knows it (the engine's label)", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>,
    );
    act(() => store.setState({ canUndo: true, undoLabel: "Delete beach-01.mov" }));
    expect(within(screen.getByRole("banner")).getByRole("button", { name: "Undo" })).toHaveAttribute("title", "Undo Delete beach-01.mov  Ctrl+Z");
  });
});

describe("edit labels", () => {
  it("gives the engine the imperative undo label, and keeps the past tense for the status", async () => {
    const client = new FixtureClient();
    const apply = vi.spyOn(client, "applyEdit");
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    await store.getState().edit({ type: "delete", clipIds: ["c-beach"] }, "Deleted beach.mov", "Delete beach.mov");
    expect(apply).toHaveBeenCalledWith("p-walkthrough", { type: "delete", clipIds: ["c-beach"] }, "Delete beach.mov");
    expect(store.getState().toast?.text).toBe("Deleted beach.mov");
  });

  it("sends no toast-only suffix: a split skipping a locked track is just Split <clip>", async () => {
    const client = new FixtureClient();
    const apply = vi.spyOn(client, "applyEdit");
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>,
    );
    const p = store.getState().project!;
    const clip = p.sequence.clips.find((c) => c.id === "c-interview")!;
    const sound = p.sequence.clips.find((c) => c.linkId === clip.linkId && c.id !== clip.id)!;
    // Lock the interview's sound track, so the split skips it and says so in the status.
    const tracks = p.sequence.tracks.map((t) => (t.id === sound.trackId ? { ...t, locked: true } : t));
    act(() => {
      store.setState({ project: { ...p, sequence: { ...p.sequence, tracks } } });
      store.getState().seek(clip.start + 5);
      store.getState().selectClips([clip.id, sound.id]);
    });
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Split at playhead" })));
    expect(store.getState().toast?.text).toMatch(/ · skipped locked /);
    const label = (apply.mock.calls.at(-1) as unknown[])[2];
    expect(label).toMatch(/^Split \S+$/);
  });
});
