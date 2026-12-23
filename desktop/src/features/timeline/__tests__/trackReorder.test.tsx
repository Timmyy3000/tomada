import { act, configure, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { useItemDrag } from "../../../app/dnd/itemDrag";
import { Timeline } from "../Timeline";

configure({ reactStrictMode: true });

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
const grip = (name: string) => screen.getByRole("button", { name });
const top = (id: string) => Number.parseFloat(document.querySelector<HTMLElement>(`[data-track-id="${id}"]`)!.style.top);
const rule = () => document.querySelector('[class*="reorderRule"]');
/** The row that is lifted, and how far it has gone. */
const lifted = () => document.querySelector<HTMLElement>("[data-moving]");
const by = () => Number.parseFloat(lifted()!.style.transform.slice("translateY(".length));

describe("track reorder (22H)", () => {
  it("Alt+Down on a focused icon moves the track one place, keeps focus on it and says where it went", async () => {
    const store = await setup();
    const a1 = grip("Track A1 role and colour");
    a1.focus();
    fireEvent.keyDown(a1, { key: "ArrowDown", altKey: true });
    await waitFor(() => expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]));
    expect(screen.getByText("Audio track moved to position 2 of 2")).toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(grip("Track A2 role and colour")));
    // Already last: nothing happens, and one Undo puts it back.
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown", altKey: true });
    expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]);
    await act(() => store.getState().undo());
    expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a1 A1", "t-a2 A2"]);
  });

  it("a drag up or down lifts the row and shows a line at a valid gap, and a drop commits once", async () => {
    const store = await setup();
    const music = grip("Track A2 role and colour");
    // jsdom has no layout: rows sit at their style tops, so clientY is measured from the dragged row's top.
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    expect(lifted()).toBeNull();
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    expect(lifted()).toHaveAttribute("data-track-id", "t-a2");
    expect(by()).toBe(top("t-a1") + 2 - top("t-a2"));
    expect(music).not.toHaveAttribute("data-invalid");
    // Halfway between the two rows, 3 px thick.
    expect(Number.parseFloat((rule() as HTMLElement).style.top) + 1.5).toBe(top("t-a1") - 2);
    fireEvent.pointerUp(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    // The click that ends the drag isn't one on the icon.
    fireEvent.click(music);
    expect(screen.queryByRole("menu")).toBeNull();
    await waitFor(() => expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]));
    expect(lifted()).toBeNull();
    expect(store.getState().undoLabel).not.toBeUndefined();
  });

  it("over the other kind the drop is refused with no rule; Escape cancels", async () => {
    const store = await setup();
    const before = order(store);
    const music = grip("Track A2 role and colour");
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    expect(music).toHaveAttribute("data-invalid");
    expect(rule()).toBeNull();
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(lifted()).toBeNull();
    expect(rule()).toBeNull();
    fireEvent.pointerUp(music, { clientY: 0, pointerId: 1 });
    expect(order(store)).toEqual(before);
  });

  it("a drop over the other kind, after passing a valid gap, changes nothing", async () => {
    const store = await setup();
    const before = order(store);
    const undo = store.getState().undoLabel;
    const music = grip("Track A2 role and colour");
    fireEvent.pointerDown(music, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(music, { clientY: top("t-a1") + 2 - top("t-a2"), pointerId: 1 });
    expect(rule()).not.toBeNull();
    fireEvent.pointerMove(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    fireEvent.pointerUp(music, { clientY: top("t-v2") - top("t-a2"), pointerId: 1 });
    await act(async () => {});
    expect(order(store)).toEqual(before);
    expect(store.getState().undoLabel).toBe(undo);
    expect(lifted()).toBeNull();
  });

  it("sideways, or where there is one track of its kind, the icon goes to the Agent instead", async () => {
    const store = await setup();
    const before = order(store);
    const music = grip("Track A2 role and colour");
    fireEvent.pointerDown(music, { button: 0, clientX: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(music, { clientX: 20, clientY: 3, pointerId: 1 });
    fireEvent.pointerMove(music, { clientX: 60, clientY: 8, pointerId: 1 });
    expect(lifted()).toBeNull();
    expect(useItemDrag.getState().item).toMatchObject({ kind: "reference", target: { kind: "track", trackId: "t-a2" } });
    fireEvent.pointerUp(music, { clientX: 60, clientY: 8, pointerId: 1 });
    await act(async () => void (await store.getState().edit({ type: "removeTrack", trackId: "t-a1" }, "Deleted A1")));
    const only = grip("Track A2 role and colour");
    fireEvent.pointerDown(only, { button: 0, clientX: 0, clientY: 0, pointerId: 2 });
    fireEvent.pointerMove(only, { clientX: 0, clientY: 30, pointerId: 2 });
    expect(lifted()).toBeNull();
    fireEvent.pointerUp(only, { clientX: 0, clientY: 30, pointerId: 2 });
    expect(order(store)).not.toEqual(before);
  });

  it("lets go of a track that an agent or an undo takes away, and of any drag when the tracks change", async () => {
    const store = await setup();
    await act(async () => void (await store.getState().edit({ type: "addTrack", track: { ...store.getState().project!.sequence.tracks.at(-1)!, id: "t-a3", ref: "A3" }, index: 4 }, "x")));
    const tracksNow = () => order(store).length;
    const take = (name: string) => {
      const icon = grip(name);
      fireEvent.pointerDown(icon, { button: 0, clientY: 0, pointerId: 1 });
      fireEvent.pointerMove(window, { clientY: -40, pointerId: 1 });
      expect(lifted()).not.toBeNull();
    };
    take("Track A3 role and colour");
    await act(async () => void (await store.getState().undo()));
    expect(tracksNow()).toBe(4);
    expect(lifted()).toBeNull();
    const before = order(store);
    fireEvent.pointerMove(window, { clientY: -60, pointerId: 1 });
    fireEvent.pointerUp(window, { clientY: -60, pointerId: 1 });
    expect(lifted()).toBeNull();
    // Another track than the one in the hand.
    await act(async () => void (await store.getState().redo()));
    take("Track A2 role and colour");
    await act(async () => void (await store.getState().undo()));
    expect(lifted()).toBeNull();
    fireEvent.pointerUp(window, { clientY: -40, pointerId: 1 });
    await act(async () => {});
    expect(order(store)).toEqual(before);
  });

  it("moves it from its menu too", async () => {
    const store = await setup();
    fireEvent.click(grip("Track A1 role and colour"));
    expect(screen.getByRole("menuitem", { name: "Move up" })).toBeDisabled();
    fireEvent.click(screen.getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(order(store)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]));
  });
});
