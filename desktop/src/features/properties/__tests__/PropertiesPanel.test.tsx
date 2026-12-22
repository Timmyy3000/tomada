import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../PropertiesPanel";

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}

const clip = (store: Awaited<ReturnType<typeof setup>>["store"], id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!;

// Shared checkout runs several suites at once; keep slow machines from timing out.
vi.setConfig({ testTimeout: 20_000 });

const open = (user: ReturnType<typeof userEvent.setup>, section: string) => user.click(screen.getByRole("button", { name: new RegExp(`^${section}`) }));

describe("Properties panel", () => {
  it("prompts when nothing is selected", async () => {
    await setup();
    expect(screen.getByText("Select a clip to see its properties.")).toBeInTheDocument();
  });

  it("extends the end by one frame through the store", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-beach"]));
    await open(user, "Time");
    await user.click(screen.getByRole("button", { name: "End +1 frame" }));
    await waitFor(() => expect(clip(store, "c-beach").duration).toBe(241), { timeout: 5000 });
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("8.03 s");
    expect(store.getState().canUndo).toBe(true);
  });

  it("trims the end by one frame from the keyboard", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await open(user, "Time");
    expect(screen.getByRole("heading", { name: "product.mp4" })).toHaveClass("selectable");
    expect(screen.getByTestId("clip-duration").closest("dd")).toHaveClass("selectable");
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("8.00 s");

    // product.mp4 uses its whole 8 s source, so +1 at the end is bounded; shorten first, then extend.
    await user.click(screen.getByRole("button", { name: "End −1 frame" }));
    await waitFor(() => expect(clip(store, "c-product").duration).toBe(239), { timeout: 5000 });
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("7.97 s");
    await user.click(screen.getByRole("button", { name: "End +1 frame" }));
    await waitFor(() => expect(clip(store, "c-product").duration).toBe(240), { timeout: 5000 });
  });

  it("trims the start of a clip with source handle", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-beach"]));
    await open(user, "Time");
    await user.click(screen.getByRole("button", { name: "Start −1 frame" }));
    await waitFor(() => expect(clip(store, "c-beach").duration).toBe(241), { timeout: 5000 });
    expect(clip(store, "c-beach").start).toBe(719);
  });

  it("summarises several clips and shows asset usage", async () => {
    const { store } = await setup();
    act(() => store.getState().selectClips(["c-street", "c-beach"]));
    expect(screen.getByRole("heading", { name: "2 clips selected" })).toBeInTheDocument();
    expect(screen.getAllByText("00:00:32:00")).toHaveLength(2); // To and total span (0:00 to 0:32)

    act(() => {
      store.getState().selectClips([]);
      store.getState().selectAsset("m-interview");
    });
    expect(screen.getByText("Used once on the timeline")).toBeInTheDocument();
    expect(screen.getByText("1280 × 720")).toBeInTheDocument();
  });

  it("treats a linked picture and sound selection as one clip", async () => {
    const { store } = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    expect(screen.getByRole("heading", { name: "interview-b.mp4" })).toBeInTheDocument();
    expect(screen.getByText("Video on V1, 0:06.0 to 0:24.0, with its sound")).toBeInTheDocument();
    act(() => store.getState().selectClips(["c-music"]));
    expect(screen.getByText(/^Music on A\d, /)).toBeInTheDocument();
  });

  it("trims a linked picture and sound together", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await open(user, "Time");
    const before = [clip(store, "c-interview").duration, clip(store, "c-interview-a").duration];
    await user.click(screen.getByRole("button", { name: "End −1 frame" }));
    await waitFor(() => expect(clip(store, "c-interview").duration).toBe(before[0]! - 1), { timeout: 5000 });
    expect(clip(store, "c-interview-a").duration).toBe(before[1]! - 1);
    await act(() => store.getState().undo());
    expect(clip(store, "c-interview").duration).toBe(before[0]);
    expect(clip(store, "c-interview-a").duration).toBe(before[1]);
  });

  it("holds a linked pair when either track is locked", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "track", trackId: "t-a1", patch: { locked: true } }, "Locked A1"));
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await open(user, "Time");
    expect(screen.getByRole("button", { name: "End −1 frame" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "End −1 frame" })).toBeEnabled());
  });

  it("opens one section at a time, saves what was typed in the one that closes, and leaves the next clip's open", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await act(async () => void (await store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "b1", effect: "blur", radius: 5 } }, "Blur")));
    const radius = screen.getByRole("textbox", { name: "Blur radius in pixels" }); // opened by the effect that was added
    await user.clear(radius);
    await user.type(radius, "9");
    await open(user, "Time");
    expect(screen.queryByRole("textbox", { name: "Blur radius in pixels" })).toBeNull();
    await waitFor(() => expect(clip(store, "c-product").effects?.[0]?.radius).toBe(9));
    expect(screen.getByRole("button", { name: /^Time/ })).toHaveFocus();
    act(() => store.getState().selectClips(["c-beach"]));
    expect(screen.getByRole("button", { name: "End +1 frame" })).toBeInTheDocument();
  });
});
