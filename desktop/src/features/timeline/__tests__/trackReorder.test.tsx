import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

/** 22H: the demo has V2 Inset, V1 Video, then A1 Audio and A2 Music. */
async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  return store;
}
const order = (store: Awaited<ReturnType<typeof setup>>) => store.getState().project!.sequence.tracks.map((t) => `${t.id} ${t.ref}`);
const grip = (name: RegExp) => screen.getByRole("button", { name });
const top = (id: string) => Number.parseFloat(document.querySelector<HTMLElement>(`[data-track-id="${id}"]`)!.style.top);
const rule = () => document.querySelector('[class*="reorderRule"]');
const ghost = () => document.querySelector<HTMLElement>('[class*="reorderGhost"]');

describe("track reorder (22H)", () => {
  it("Alt+Down on a focused grip moves the track one place, keeps focus on it and says where it went", async () => {
    const store = await setup();
    const a1 = grip(/^Move Audio track, A1$/);
    a1.focus();
    fireEvent.keyDown(a1, { key: "ArrowDown", altKey: true });
    await waitFor(() => expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]));
    expect(screen.getByText("Audio track moved to position 2 of 2")).toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(grip(/^Move Audio track, A2$/)));
    // Already last: nothing happens, and one Undo puts it back.
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown", altKey: true });
    expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]);
    await act(() => store.getState().undo());
    expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a1 A1", "t-a2 A2"]);
  });

  it("drag shows a ghost and an insertion rule at a valid gap, and a drop commits once", async () => {
    const store = await setup();
    const music = grip(/^Move Music track, A2$/);
    // jsdom has no layout: rows sit at their style tops, so clientY is measured from the dragged row's top.
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    expect(ghost()).toHaveTextContent("Music");
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    expect(ghost()).not.toHaveAttribute("data-invalid");
    // As 22H2 draws it: the ghost sits just above the rule, its 32 px bottom 4 px clear of the line's centre.
    const ruleCentre = Number.parseFloat((rule() as HTMLElement).style.top) + 1;
    expect(top("t-a2") + Number.parseFloat(ghost()!.style.top) + 32).toBe(ruleCentre - 4);
    fireEvent.pointerUp(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    await waitFor(() => expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]));
    expect(ghost()).toBeNull();
    expect(store.getState().undoLabel).not.toBeUndefined();
  });

  it("over the other kind the drop is refused with no rule; Escape cancels", async () => {
    const store = await setup();
    const before = order(store);
    const music = grip(/^Move Music track, A2$/);
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    expect(ghost()).toHaveAttribute("data-invalid");
    expect(rule()).toBeNull();
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(ghost()).toBeNull();
    expect(rule()).toBeNull();
    fireEvent.pointerUp(music, { clientY: 0, pointerId: 1 });
    expect(order(store)).toEqual(before);
  });

  it("a drop over the other kind, after passing a valid gap, changes nothing", async () => {
    const store = await setup();
    const before = order(store);
    const undo = store.getState().undoLabel;
    const music = grip(/^Move Music track, A2$/);
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    fireEvent.pointerMove(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    fireEvent.pointerUp(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    await act(async () => {});
    expect(order(store)).toEqual(before);
    expect(store.getState().undoLabel).toBe(undo);
    expect(ghost()).toBeNull();
  });

  it("shows no grip on a kind with one track", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    await store.getState().edit({ type: "removeTrack", trackId: "t-a2" }, "Deleted A2");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    expect(screen.queryByRole("button", { name: /^Move Audio track/ })).toBeNull();
    expect(screen.getByRole("button", { name: /^Move Video track, V1$/ })).toBeInTheDocument();
  });
});
