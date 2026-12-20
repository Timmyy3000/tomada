import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

const FPS = 30;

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

const clip = (name: RegExp) => screen.getAllByRole("button", { name }).find((el) => el.hasAttribute("data-clip-id"))!;
const press = (el: Element, opts: Partial<PointerEventInit> = {}) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 10, clientY: 10, ...opts });
  fireEvent.pointerUp(window, { button: 0, clientX: 10, clientY: 10 });
};

describe("Timeline", () => {
  it("shows tracks, clips and the precise timecode", async () => {
    await setup();
    expect(screen.getByText("V2")).toBeInTheDocument();
    expect(screen.getByText("A1")).toBeInTheDocument();
    expect(clip(/^product\.mp4, V2, 0:12 to 0:20/)).toBeInTheDocument();
    expect(screen.getByText(/00:00:00:00/)).toBeInTheDocument();
    expect(screen.getByText("/ 00:00:32:00")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Fit to width" })).toHaveAttribute("aria-pressed", "true");
  });

  it("calls a text clip Title, and its end can be dragged longer", async () => {
    const store = await setup();
    const title = () => store.getState().project!.sequence.clips.find((c) => c.id === "c-title")!;
    expect(clip(/^Title, V2, 0:00 to 0:04/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Missing media/ })).toBeNull();
    press(clip(/^Title, V2/));
    const before = title().duration;
    const handle = clip(/^Title, V2/).querySelector('[data-edge="end"]')!;
    fireEvent.pointerDown(handle, { button: 0, clientX: 100, clientY: 10 });
    fireEvent.pointerMove(window, { clientX: 400, clientY: 10 });
    fireEvent.pointerUp(window, { clientX: 400, clientY: 10 });
    await waitFor(() => expect(title().duration).toBeGreaterThan(before));
  });

  it("clicking a clip selects it and its linked partner; Alt selects just the one", async () => {
    const store = await setup();
    press(clip(/^interview-b\.mp4, V1/));
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-interview-a"]);
    expect(store.getState().selectedAssetId).toBe("m-interview");
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("aria-pressed", "true");
    press(clip(/^interview-b\.mp4, V1/), { altKey: true });
    // Already selected: Alt-click keeps the selection; select fresh with Alt from an empty selection.
    act(() => store.getState().selectClips([]));
    press(clip(/^interview-b\.mp4, V1/), { altKey: true });
    expect(store.getState().selectedClipIds).toEqual(["c-interview"]);
    press(clip(/^product\.mp4/), { shiftKey: true });
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-product"]);
  });

  it("Delete removes the selection and Undo restores it", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const el = clip(/^product\.mp4/);
    el.focus();
    await act(async () => {
      fireEvent.keyDown(el, { key: "Delete" });
    });
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(false));
    expect(store.getState().toast?.text).toBe("Deleted product.mp4");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Undo" })));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(true);
  });

  it("splits clips under the playhead into two", async () => {
    const store = await setup();
    act(() => store.getState().seek(13 * FPS));
    press(clip(/^product\.mp4/));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Split at playhead" })));
    const products = store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-product");
    expect(products).toHaveLength(2);
    expect(products.map((c) => [c.start, c.duration])).toEqual([
      [12 * FPS, FPS],
      [13 * FPS, 7 * FPS],
    ]);
    expect(store.getState().toast?.text).toBe("Split product.mp4 at 0:13");
  });

  it("S splits with the timeline focused", async () => {
    const store = await setup();
    act(() => store.getState().seek(10 * FPS));
    const before = store.getState().project!.sequence.clips.length;
    const el = clip(/^interview-b\.mp4, V1/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "s" }));
    // Nothing selected: everything under the playhead (interview picture + sound, music) splits.
    await waitFor(() => expect(store.getState().project!.sequence.clips.length).toBe(before + 3));
  });

  it("Alt+arrow nudges the selection one frame, ignoring snapping", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const el = clip(/^product\.mp4/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "ArrowLeft", altKey: true }));
    await waitFor(() => expect(store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!.start).toBe(12 * FPS - 1));
    expect(store.getState().toast?.text).toBe("Moved product.mp4 1 frame earlier");
  });

  it("hiding a track toggles aria-pressed and dims its clips", async () => {
    const store = await setup();
    const hide = screen.getByRole("button", { name: "Hide V2" });
    expect(hide).toHaveAttribute("aria-pressed", "false");
    await act(async () => fireEvent.click(hide));
    expect(screen.getByRole("button", { name: "Show V2" })).toHaveAttribute("aria-pressed", "true");
    expect(clip(/^product\.mp4/)).toHaveAttribute("data-dim");
    expect(store.getState().toast?.text).toBe("Hid V2");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Mute A1" })));
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("data-dim");
  });

  it("locked tracks don't move or delete", async () => {
    const store = await setup();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Lock V2" })));
    press(clip(/^product\.mp4/));
    expect(clip(/^product\.mp4/)).toHaveAttribute("data-locked");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Delete" })));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(true);
  });

  it("clicking an empty lane clears the selection", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const lane = clip(/^product\.mp4/).parentElement!;
    fireEvent.pointerDown(lane, { button: 0 });
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("zoom controls and Shift+Z fit", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(store.getState().zoom).toBe(2);
    expect(screen.getByRole("button", { name: "Fit to width" })).toHaveAttribute("aria-pressed", "false");
    fireEvent.keyDown(document.body, { key: "Z", shiftKey: true });
    expect(store.getState().zoom).toBe(1);
  });
});
