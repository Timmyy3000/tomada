import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { keyframesOf } from "../../../domain/properties";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../../viewer/Viewer";
import { EffectsPanel } from "../EffectsPanel";

vi.setConfig({ testTimeout: 20_000 });

// product.mp4 on V2: 0:12–0:20 (360–600) at 38%.
const ZOOM = [
  { at: 6, value: 30, ease: "linear" },
  { at: 126, value: 38, ease: "smooth" },
];

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  act(() => store.getState().setRailTool("effects"));
  act(() => store.getState().selectClips(["c-product"]));
  render(
    <StoreContext.Provider value={store}>
      <EffectsPanel />
      <Viewer />
    </StoreContext.Provider>,
  );
  const user = userEvent.setup({ delay: null });
  await user.click(screen.getByRole("tab", { name: "Motion" }));
  return { store, user };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const product = (store: Store) => store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!;
const layer = () => document.querySelector<HTMLElement>('[data-layer="c-product"]');

describe("Motion: Zoom in (17E)", () => {
  it("shows one preview at a time: Zoom in drops a Blur preview, and Blur drops Zoom in (review P2)", async () => {
    const { store, user } = await setup();
    // A Blur preview that survives onto Motion (leaving Filters drops its own, so set it here): the pick still drops it.
    act(() => store.getState().setEffectPreview({ clipId: "c-product", effects: [{ id: "fx1", effect: "blur", radius: 12 }], label: "Blur" }));
    expect(screen.getByText("Preview · Blur")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(store.getState().effectPreview).toBeNull();
    expect(store.getState().motionPreview).toMatchObject({ label: "Zoom in" });
    expect(screen.queryByText("Preview · Blur")).toBeNull();
    expect(screen.getByText("Zoom in · 30%")).toBeInTheDocument();
    // Leaving Motion drops its preview with its Apply and Cancel; Blur then shows alone.
    await user.click(screen.getByRole("tab", { name: "Filters" }));
    expect(store.getState().motionPreview).toBeNull();
    await user.click(screen.getByRole("button", { name: "Blur" }));
    expect(store.getState().effectPreview).toMatchObject({ label: "Blur" });
  });

  it("previews Zoom in in the viewer only: 30% at 0:12 up to 38% at 0:16", async () => {
    const { store, user } = await setup();
    expect(screen.getAllByRole("button", { name: /coming soon$/ })).toHaveLength(5);
    // Each motion tile draws its direction over the picture (60218).
    for (const name of ["Zoom in", "Rise, coming soon", "Slide left, coming soon"]) expect(screen.getByRole("button", { name }).querySelector("svg")).not.toBeNull();
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(store.getState().motionPreview).toEqual({ clipId: "c-product", label: "Zoom in", keys: ZOOM });
    expect(store.getState().frame).toBe(366);
    expect(screen.getByText("Zoom in · 4 s")).toBeInTheDocument();
    expect(screen.getByText("Zoom in · 30%")).toBeInTheDocument();
    expect(layer()!.style.transform).toContain("scale(0.3)");
    act(() => store.getState().seek(486));
    expect(layer()!.style.transform).toContain("scale(0.38)");
    expect(screen.getByText("Zoom in · 38%")).toBeInTheDocument();
    // Play preview runs the motion from its first key and stops on its last. jsdom's playback clock isn't the real
    // one, so the test notes where Play started and then moves the frame a tick past the end itself.
    let startedAt = -1;
    const setPlaying = vi.spyOn(store.getState(), "setPlaying").mockImplementation((playing) => {
      if (playing) startedAt = store.getState().frame;
      store.setState({ playing });
    });
    await user.click(screen.getByRole("button", { name: "Play preview" }));
    expect(startedAt).toBe(366);
    expect(setPlaying).toHaveBeenLastCalledWith(true);
    act(() => store.setState({ frame: 490 }));
    expect(setPlaying).toHaveBeenLastCalledWith(false);
    expect(store.getState().playing).toBe(false);
    expect(store.getState().frame).toBe(486);
    setPlaying.mockRestore();
    act(() => store.getState().seek(486));
    expect(product(store).keyframes).toBeUndefined();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(store.getState().motionPreview).toBeNull();
    expect(store.getState().canUndo).toBe(false);
  });

  it("applies as one edit of real Scale keys, the second selected", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    await user.click(screen.getByRole("button", { name: "Apply to product.mp4" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })).toEqual(ZOOM));
    expect(store.getState().toast?.text).toBe("Applied Zoom in to product.mp4");
    expect(store.getState().selectedKey).toEqual({ clipId: "c-product", target: { property: "scale" }, at: 126 });
    expect(store.getState().motionPreview).toBeNull();
    await act(() => store.getState().undo());
    expect(product(store).keyframes).toBeUndefined();
  });

  it("asks before replacing Scale keys, and leaves other properties' keys alone", async () => {
    const { store, user } = await setup();
    const key = (property: "scale" | "opacity", at: number, value: number) => store.getState().edit({ type: "keyframe", clipId: "c-product", target: { property }, at, set: { value } }, "x");
    await act(() => key("scale", 0, 50));
    await act(() => key("scale", 60, 60));
    await act(() => key("opacity", 30, 40));
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    await user.click(screen.getByRole("button", { name: "Apply to product.mp4" }));
    const dialog = screen.getByRole("alertdialog", { name: "Replace 2 Scale keyframes?" });
    expect(dialog).toHaveTextContent("Zoom in changes Scale on product.mp4. Other properties stay as they are.");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(keyframesOf(product(store), { property: "scale" }).map((k) => k.value)).toEqual([50, 60]);
    await user.click(screen.getByRole("button", { name: "Apply to product.mp4" }));
    await user.click(screen.getByRole("button", { name: "Replace keyframes" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })).toEqual(ZOOM));
    expect(keyframesOf(product(store), { property: "opacity" })).toEqual([{ at: 30, value: 40, ease: "linear" }]);
    // One undo step puts the old Scale keys back.
    await act(() => store.getState().undo());
    expect(keyframesOf(product(store), { property: "scale" }).map((k) => k.value)).toEqual([50, 60]);
  });

  it("is off while the engine can't keyframe, and says so", async () => {
    const client = new FixtureClient();
    const real = client.unsupported.bind(client);
    vi.spyOn(client, "unsupported").mockImplementation((cap) => (cap === "keyframe" ? "The engine has no clip keyframes yet." : real(cap)));
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    act(() => store.getState().selectClips(["c-product"]));
    render(
      <StoreContext.Provider value={store}>
        <EffectsPanel />
      </StoreContext.Provider>,
    );
    const user = userEvent.setup({ delay: null });
    await user.click(screen.getByRole("tab", { name: "Motion" }));
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(screen.getByRole("button", { name: "Apply to product.mp4" })).toBeDisabled();
    expect(screen.getByText("The engine has no clip keyframes yet.")).toBeInTheDocument();
  });

  it("drops the motion preview when an added clip takes over as the target", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-interview"]));
    await user.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(store.getState().motionPreview?.clipId).toBe("c-interview");
    act(() => store.getState().selectClips(["c-product"], true));
    expect(store.getState().motionPreview).toBeNull();
  });
});
