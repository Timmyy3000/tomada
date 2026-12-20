import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EditorShell } from "../EditorShell";

vi.setConfig({ testTimeout: 30_000 });

describe("Undo in the editor top bar (decision 0037)", () => {
  it("sits in the top bar after the save state, is disabled until there is an edit, and undoes it", async () => {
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
    // Right after the save status, so the toolbar positions stay fixed.
    expect(within(top).getByText(/Not saved to disk|Saved/).closest("[role=status]")!.nextElementSibling).toBe(undo);
    // The timeline toolbar no longer carries it.
    expect(within(screen.getByRole("toolbar", { name: "Timeline tools" })).queryByRole("button", { name: "Undo" })).toBeNull();

    const before = store.getState().project!.sequence.clips.length;
    act(() => store.getState().selectClips(["c-beach"]));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Delete" })));
    expect(store.getState().project!.sequence.clips.length).toBeLessThan(before);
    expect(undo).toBeEnabled();
    await act(async () => fireEvent.click(undo));
    expect(store.getState().project!.sequence.clips.length).toBe(before);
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
  it("passes the notice's label to the client, which gives it to the engine as the undo label", async () => {
    const client = new FixtureClient();
    const apply = vi.spyOn(client, "applyEdit");
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    await store.getState().edit({ type: "delete", clipIds: ["c-beach"] }, "Deleted beach.mov");
    expect(apply).toHaveBeenCalledWith("p-walkthrough", { type: "delete", clipIds: ["c-beach"] }, "Deleted beach.mov");
  });
});
