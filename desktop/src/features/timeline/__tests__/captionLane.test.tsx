import { act, configure, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { captionTrack, clampCueEdge, formatTenths } from "../../../domain/captions";
import { createEditorStore, selectActiveChat, StoreContext } from "../../../state/store";
import { CaptionLane } from "../CaptionLane";

// As the app runs: React calls an updater twice, the second time after the event it came from is over.
configure({ reactStrictMode: true });

// 30 fps, one pixel per frame: a 15 px drag is half a second.
async function setup(locked = false, ppf = 1) {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const track = captionTrack([
    { id: "q1", start: 240, end: 360, text: "Then we made a sample." },
    { id: "q2", start: 360, end: 480, text: "This is our first pour." },
    { id: "q3", start: 480, end: 600, text: "Let it steep for a minute." },
  ]);
  await act(() => store.getState().edit({ type: "setCaptions", captions: { ...track, locked } }, "x"));
  const lane = () => <CaptionLane seq={store.getState().project!.sequence} top={26} ppf={ppf} width={960} headerWidth={76} />;
  const view = render(<StoreContext.Provider value={store}>{lane()}</StoreContext.Provider>);
  store.subscribe(() => view.rerender(<StoreContext.Provider value={store}>{lane()}</StoreContext.Provider>));
  return { store, view, user: userEvent.setup({ delay: null }) };
}
const cue = (store: Awaited<ReturnType<typeof setup>>["store"], id: string) => store.getState().project!.sequence.captions!.cues.find((c) => c.id === id)!;
const edge = (view: ReturnType<typeof render>, i: number, which: "start" | "end") =>
  view.container.querySelectorAll<HTMLElement>(`[data-edge="${which}"]`)[i]!;

describe("CC lane (18C, 18E)", () => {
  it("selects a cue and seeks to its start, the same selection the transcript and viewer use", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Caption 0:12, This is our first pour." }));
    expect(store.getState().selectedCueId).toBe("q2");
    expect(store.getState().frame).toBe(360);
    expect(screen.getByRole("button", { name: "Caption 0:12, This is our first pour." })).toHaveAttribute("aria-pressed", "true");
  });

  it("shows no words where only a letter would fit, and can still be chosen there", async () => {
    // 120 frames each: 28 px wide at a quarter of a pixel, 34 px at 0.3.
    const { store, view, user } = await setup(false, 0.25);
    expect(view.container.querySelector("[data-cue]")).toHaveTextContent("");
    expect(view.container).not.toHaveTextContent("This is our first pour.");
    await user.click(screen.getByRole("button", { name: "Caption 0:12, This is our first pour." }));
    expect(store.getState().selectedCueId).toBe("q2");
    view.unmount();
    expect((await setup(false, 0.3)).view.container).toHaveTextContent("This is our first pour.");
  });

  it("adds a caption, or all of them, to the agent's message while picking, and selects and moves nothing", async () => {
    const { store, view, user } = await setup();
    const at = store.getState().frame;
    act(() => store.getState().startPick());
    expect(view.container.querySelector("[data-edge]")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Pick caption 0:12, This is our first pour." }));
    act(() => store.getState().startPick());
    await user.click(screen.getByRole("button", { name: "Pick all captions" }));
    expect(selectActiveChat(store.getState())!.draftReferences.map((r) => r.target)).toEqual([
      { kind: "captions", cueId: "q2", label: "This is our first pour.", start: 360, end: 480 },
      { kind: "captions", label: "Captions", start: 240, end: 600 },
    ]);
    expect([store.getState().selectedCueId, store.getState().frame]).toEqual([null, at]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("drags an end on whole frames, shows the time, and commits once: 0:16 → 0:15.5, next start unchanged", async () => {
    const { store, view } = await setup();
    const h = edge(view, 1, "end");
    fireEvent.pointerDown(h, { button: 0, clientX: 100, pointerId: 1 });
    fireEvent.pointerMove(h, { clientX: 90.4, pointerId: 1 });
    expect(screen.getByRole("status")).toHaveTextContent("Ends 0:15.20");
    fireEvent.pointerMove(h, { clientX: 85, pointerId: 1 });
    expect(screen.getByRole("status")).toHaveTextContent("Ends 0:15.15");
    expect(cue(store, "q2").end).toBe(480);
    fireEvent.pointerUp(h, { clientX: 85, pointerId: 1 });
    await act(async () => {});
    expect(cue(store, "q2")).toMatchObject({ start: 360, end: 465 });
    expect(cue(store, "q3").start).toBe(480);
    expect(screen.queryByRole("status")).toBeNull();
    // One edit: a single undo puts the end back.
    await act(() => store.getState().undo());
    expect(cue(store, "q2").end).toBe(480);
  });

  it("stops at the neighbour and at one frame long; Escape drops the drag without an edit", async () => {
    const { store, view } = await setup();
    const h = edge(view, 1, "end");
    fireEvent.pointerDown(h, { button: 0, clientX: 0, pointerId: 1 });
    fireEvent.pointerMove(h, { clientX: 500, pointerId: 1 });
    expect(screen.getByRole("status")).toHaveTextContent("0:16.0");
    fireEvent.pointerMove(h, { clientX: -500, pointerId: 1 });
    expect(screen.getByRole("status")).toHaveTextContent("0:12.0");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("status")).toBeNull();
    fireEvent.pointerUp(h, { clientX: -500, pointerId: 1 });
    await act(async () => {});
    expect(cue(store, "q2")).toMatchObject({ start: 360, end: 480 });
    expect(clampCueEdge(store.getState().project!.sequence.captions!.cues, "q2", "end", -500)).toBe(361);
    expect(clampCueEdge(store.getState().project!.sequence.captions!.cues, "q2", "start", 0)).toBe(360);
    expect(formatTenths(465, 30)).toBe("0:15.5");
  });

  it("has no edges to drag on a locked track, and the eye and lock change the captions track", async () => {
    const { store, view, user } = await setup(true);
    expect(view.container.querySelector("[data-edge]")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Unlock captions" }));
    expect(store.getState().project!.sequence.captions!.locked).toBe(false);
    expect(view.container.querySelectorAll("[data-edge]")).toHaveLength(6);
    await user.click(screen.getByRole("button", { name: "Captions row" }));
    await user.click(screen.getByRole("menuitem", { name: "Lock" }));
    expect(screen.getByRole("button", { name: "Captions row" })).toHaveFocus();
    expect(store.getState().project!.sequence.captions!.locked).toBe(true);
    await user.click(screen.getByRole("button", { name: "Unlock captions" }));
    await user.click(screen.getByRole("button", { name: "Hide captions" }));
    expect(store.getState().project!.sequence.captions!.hidden).toBe(true);
    expect(screen.getByRole("button", { name: "Show captions" })).toHaveAttribute("aria-pressed", "true");
  });
});
