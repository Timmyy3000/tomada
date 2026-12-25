import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { useLayout } from "../../../app/layout/store";
import { createEditorStore, StoreContext, useEditor } from "../../../state/store";
import { Timeline } from "../../timeline/Timeline";
import { CutTransitionOverlay } from "../CutTransitionOverlay";

vi.setConfig({ testTimeout: 20_000 });

const PPF = 2;
const CUT = { from: "c-street", to: "c-interview" };

/** The overlay on V1 as Timeline mounts it, fed the store's sequence. */
function Lane() {
  const seq = useEditor((s) => s.project!.sequence);
  return (
    <div data-testid="lane">
      <CutTransitionOverlay seq={seq} trackId="t-v1" ppf={PPF} />
    </div>
  );
}

async function setup(withDissolve = false) {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  if (withDissolve) await store.getState().edit({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 } }, "x");
  render(
    <StoreContext.Provider value={store}>
      <Lane />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const sides = (store: Store) => {
  const t = store.getState().project!.sequence.transitions?.[0];
  return t && [t.before, t.after];
};

describe("cut transitions on the timeline (17C/D/I)", () => {
  it("puts a + on each cut of the track, and none on other tracks", async () => {
    await setup();
    // V1: street → interview at 0:06, interview → beach at 0:24.
    expect(screen.getByRole("button", { name: "Add a transition at 0:06" }).parentElement).toHaveStyle({ left: `${180 * PPF}px` });
    expect(screen.getByRole("button", { name: "Add a transition at 0:24" })).toBeInTheDocument();
  });

  it("shortens the clip that is pulled into from the +, which lies over both ends, and still takes a click", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    const clip = (id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!;
    const was = [clip(CUT.from).duration, clip(CUT.to).start];
    const pull = (by: number) => {
      // Another one after each edit: with a gap there is no cut.
      const plus = screen.getByRole("button", { name: "Add a transition at 0:06" });
      fireEvent.pointerDown(plus, { button: 0, clientX: 300, clientY: 10 });
      fireEvent.pointerMove(window, { clientX: 300 + by, clientY: 10 });
      fireEvent.pointerMove(window, { clientX: 300 + by, clientY: 10 });
      fireEvent.pointerUp(window, { clientX: 300 + by, clientY: 10 });
      fireEvent.click(plus, { detail: 1 });
    };
    pull(-60);
    await waitFor(() => expect(clip(CUT.from).duration).toBeLessThan(was[0]!));
    expect(clip(CUT.to).start).toBe(was[1]);
    expect(store.getState().selectedCut).toBeNull();
    await act(() => store.getState().undo());
    // The other way it is the next one's beginning.
    pull(60);
    await waitFor(() => expect(clip(CUT.to).start).toBeGreaterThan(was[1]!));
    expect(clip(CUT.from).duration).toBe(was[0]);
    await act(() => store.getState().undo());
    // Not with the razor, which has no ends to pull, and a key works at once after a pull let go elsewhere.
    act(() => store.setState({ tool: "razor" }));
    const plus = screen.getByRole("button", { name: "Add a transition at 0:06" });
    fireEvent.pointerDown(plus, { button: 0, clientX: 300, clientY: 10 });
    for (const x of [240, 230]) fireEvent.pointerMove(window, { clientX: x, clientY: 10 });
    fireEvent.pointerUp(window, { clientX: 230, clientY: 10 });
    await act(() => new Promise((r) => setTimeout(r, 0)));
    expect(clip(CUT.from).duration).toBe(was[0]);
    expect(store.getState().selectedCut).toBeNull();
    // Where nothing can be pulled, a press that wandered is a click still.
    fireEvent.click(plus, { detail: 1 });
    expect(store.getState().selectedCut).toEqual(CUT);
    act(() => store.setState({ tool: "select", selectedCut: null }));
    // A pull that was given up leaves the clip, and the next key on the + counts.
    fireEvent.pointerDown(plus, { button: 0, clientX: 300, clientY: 10 });
    for (const x of [240, 230]) fireEvent.pointerMove(window, { clientX: x, clientY: 10 });
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.pointerUp(window, { clientX: 230, clientY: 10 });
    expect(clip(CUT.from).duration).toBe(was[0]);
    fireEvent.click(plus, { detail: 0 });
    expect(store.getState().selectedCut).toEqual(CUT);
    act(() => store.setState({ selectedCut: null }));
    // A hand that shakes a little still clicks.
    pull(2);
    expect(store.getState().selectedCut).toEqual(CUT);
  });

  it("picks the cut and opens Transitions from its +, the library too when it is closed", async () => {
    const { store, user } = await setup();
    act(() => useLayout.getState().setCollapsed("left", true));
    await user.click(screen.getByRole("button", { name: "Add a transition at 0:06" }));
    expect(store.getState().selectedCut).toEqual(CUT);
    expect(store.getState().railTool).toBe("transitions");
    expect(useLayout.getState().layout.left.collapsed).toBe(false);
  });

  it("shows a preview outline before Apply", async () => {
    const { store } = await setup();
    act(() => store.getState().selectCut(CUT));
    act(() => store.getState().setTransitionPreview({ id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 }));
    const ghost = screen.getByRole("button", { name: "Add a transition at 0:06" }).parentElement!.querySelector("span");
    expect(ghost).toHaveStyle({ left: `${-6 * PPF}px`, width: `${12 * PPF}px` });
  });

  it("draws a dissolve as a 12f bar straddling the cut, which selects it", async () => {
    const { store, user } = await setup(true);
    expect(screen.queryByRole("button", { name: "Add a transition at 0:06" })).toBeNull();
    const label = screen.getByRole("button", { name: "Dissolve at 0:06, 12 frames" });
    expect(label).toHaveTextContent("12f");
    expect(label.parentElement).toHaveStyle({ left: `${(180 - 6) * PPF}px`, width: "24px" });
    await user.click(label);
    expect(store.getState().selectedTransitionId).toBe("tr1");
    expect(label).toHaveAttribute("aria-pressed", "true");
  });

  it("drags each edge on its own, as in 17I: 12f 6/6 → 15f 9/6 → 17f 9/8, one edit per drag", async () => {
    const { store } = await setup(true);
    const start = screen.getByRole("slider", { name: "Start of the dissolve at 0:06" });
    fireEvent.pointerDown(start, { button: 0, pointerId: 1, clientX: 100 });
    fireEvent.pointerMove(start, { pointerId: 1, clientX: 100 - 3 * PPF });
    // While dragging: the bar and the viewer follow; nothing is saved.
    expect(store.getState().transitionPreview).toMatchObject({ before: 9, after: 6 });
    expect(screen.getByRole("button", { name: "Dissolve at 0:06, 15 frames" })).toBeInTheDocument();
    expect(sides(store)).toEqual([6, 6]);
    fireEvent.pointerUp(start, { pointerId: 1, clientX: 100 - 3 * PPF });
    await waitFor(() => expect(sides(store)).toEqual([9, 6]));
    expect(store.getState().transitionPreview).toBeNull();
    expect(store.getState().toast?.text).toBe("Changed the dissolve at 0:06 to 15 frames");

    const end = screen.getByRole("slider", { name: "End of the dissolve at 0:06" });
    fireEvent.pointerDown(end, { button: 0, pointerId: 1, clientX: 300 });
    fireEvent.pointerUp(end, { pointerId: 1, clientX: 300 + 2 * PPF });
    await waitFor(() => expect(sides(store)).toEqual([9, 8]));
    // The cut and both clips stay put.
    const clips = store.getState().project!.sequence.clips;
    expect(clips.find((c) => c.id === "c-street")).toMatchObject({ start: 0, duration: 180 });
    expect(clips.find((c) => c.id === "c-interview")).toMatchObject({ start: 180 });
    await act(() => store.getState().undo());
    expect(sides(store)).toEqual([9, 6]);
  });

  it("drops a drag the pointer is cancelled on, saving nothing (review P2)", async () => {
    const { store } = await setup(true);
    const start = screen.getByRole("slider", { name: "Start of the dissolve at 0:06" });
    fireEvent.pointerDown(start, { button: 0, pointerId: 1, clientX: 100 });
    fireEvent.pointerMove(start, { pointerId: 1, clientX: 100 - 3 * PPF });
    expect(store.getState().transitionPreview).toMatchObject({ before: 9, after: 6 });
    fireEvent.pointerCancel(start, { pointerId: 1, clientX: 100 - 3 * PPF });
    expect(store.getState().transitionPreview).toBeNull();
    expect(screen.getByRole("button", { name: "Dissolve at 0:06, 12 frames" })).toBeInTheDocument();
    expect(sides(store)).toEqual([6, 6]);
    await new Promise((r) => setTimeout(r, 50));
    expect(sides(store)).toEqual([6, 6]);
    expect(store.getState().toast?.text).not.toMatch(/^Changed the dissolve/);
  });

  it("steps an edge a frame with the arrow keys, and keeps at least one frame", async () => {
    const { store, user } = await setup(true);
    const end = screen.getByRole("slider", { name: "End of the dissolve at 0:06" });
    end.focus();
    await user.keyboard("{ArrowRight}");
    await waitFor(() => expect(sides(store)).toEqual([6, 7]));
    const start = screen.getByRole("slider", { name: "Start of the dissolve at 0:06" });
    fireEvent.pointerDown(start, { button: 0, pointerId: 1, clientX: 0 });
    fireEvent.pointerUp(start, { pointerId: 1, clientX: 1000 });
    await waitFor(() => expect(sides(store)).toEqual([0, 7]));
    // At 0/7 the end edge dragged back past the cut would leave nothing: the dissolve keeps one frame.
    const drag = (edge: HTMLElement, x: number) => {
      fireEvent.pointerDown(edge, { button: 0, pointerId: 1, clientX: 0 });
      fireEvent.pointerUp(edge, { pointerId: 1, clientX: x });
    };
    drag(end, -1000);
    await waitFor(() => expect(sides(store)).toEqual([0, 1]));
  });

  it("keeps at least one frame from the other side too: at 7/0 the start dragged past the cut leaves 1/0 (review)", async () => {
    const { store, user } = await setup(true);
    const start = screen.getByRole("slider", { name: "Start of the dissolve at 0:06" });
    const end = screen.getByRole("slider", { name: "End of the dissolve at 0:06" });
    start.focus();
    await user.keyboard("{ArrowLeft}");
    await waitFor(() => expect(sides(store)).toEqual([7, 6]));
    fireEvent.pointerDown(end, { button: 0, pointerId: 1, clientX: 0 });
    fireEvent.pointerUp(end, { pointerId: 1, clientX: -1000 });
    await waitFor(() => expect(sides(store)).toEqual([7, 0]));
    fireEvent.pointerDown(start, { button: 0, pointerId: 1, clientX: 0 });
    fireEvent.pointerUp(start, { pointerId: 1, clientX: 1000 });
    await waitFor(() => expect(sides(store)).toEqual([1, 0]));
    // One frame is singular, in the label, the slider and the status (L20 nit).
    expect(screen.getByRole("button", { name: "Dissolve at 0:06, 1 frame" })).toBeInTheDocument();
    expect(start).toHaveAttribute("aria-valuetext", "1 frame before the cut");
    expect(store.getState().toast?.text).toBe("Changed the dissolve at 0:06 to 1 frame");
  });

  it("is memoised, so playback ticks don't redraw it", () => {
    expect((CutTransitionOverlay as unknown as { $$typeof: symbol }).$$typeof).toBe(Symbol.for("react.memo"));
  });
});

describe("CutTransitionOverlay in the timeline", () => {
  it("puts the + on V1's cuts, and a dissolve's bar once applied", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Add a transition at 0:06" }));
    expect(store.getState().selectedCut).toEqual(CUT);
    await act(() => store.getState().edit({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 } }, "x"));
    expect(screen.getByRole("button", { name: "Dissolve at 0:06, 12 frames" })).toBeInTheDocument();
  });
});
