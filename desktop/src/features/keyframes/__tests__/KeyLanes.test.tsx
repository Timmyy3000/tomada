import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { keyframesOf, radiusTarget } from "../../../domain/properties";
import { createEditorStore, selectActiveChat, StoreContext } from "../../../state/store";
import { Timeline } from "../../timeline/Timeline";
import { crowds, KeyLanes, LANE_HEIGHT } from "../KeyLanes";

vi.setConfig({ testTimeout: 20_000 });

// product.mp4 on V2 from 0:12 (360): Zoom in's Scale keys at 0:12.2 / 0:16.2, Blur radius keys at 0:13 / 0:17.
async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const product = (store: Store) => store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!;
const animate = async (store: Store) => {
  const key = (prop: "scale" | "fx:fx1", at: number, value: number) => store.getState().edit({ type: "keyframe", clipId: "c-product", target: prop === "scale" ? { property: "scale" } : radiusTarget("fx1"), at, set: { value, ease: "linear" } }, "x");
  await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx1", effect: "blur", radius: 12 } }, "x"));
  await act(() => key("scale", 6, 30));
  await act(() => key("scale", 120, 38));
  await act(() => key("fx:fx1", 30, 0));
  await act(() => key("fx:fx1", 150, 20));
};
const top = (id: string) => parseFloat(document.querySelector<HTMLElement>(`[data-track-id="${id}"]`)!.style.top);

describe("keyframe lanes in the timeline (17G/H)", () => {
  it("offers the disclosure only on an animated track, and opens a lane per animated property", async () => {
    const { store, user } = await setup();
    expect(screen.queryByRole("button", { name: "Show keyframes on V2" })).toBeNull();
    await animate(store);
    const v1 = top("t-v1");
    await user.click(screen.getByRole("button", { name: "Show keyframes on V2" }));
    const lanes = screen.getByRole("group", { name: "Keyframes on V2" });
    expect(within(lanes).getByText("Scale")).toBeInTheDocument();
    expect(within(lanes).getByText("Blur")).toBeInTheDocument();
    // Only animated properties: no Position, Rotation or Opacity lane.
    expect(within(lanes).queryByText("Position")).toBeNull();
    expect(within(lanes).getAllByRole("slider")).toHaveLength(4);
    // The rows below make room for the two lanes.
    expect(top("t-v1")).toBe(v1 + 2 * LANE_HEIGHT);
    expect(screen.getByRole("button", { name: "Hide keyframes on V2" })).toHaveAttribute("aria-expanded", "true");
  });

  it("stands for its clip while something is picked for the agent", async () => {
    const { store, user } = await setup();
    await animate(store);
    await user.click(screen.getByRole("button", { name: "Show keyframes on V2" }));
    act(() => store.getState().startPick());
    const row = screen.getByRole("slider", { name: "Scale keyframe at 0:16" }).parentElement!.parentElement!;
    const px = parseFloat(document.querySelector<HTMLElement>('[data-clip-id="c-product"]')!.style.left) / 360; // of a frame
    fireEvent.pointerDown(row, { button: 0, clientX: 240 * px });
    expect(store.getState().picking).not.toBeNull(); // no clip of V2 there
    fireEvent.pointerDown(row, { button: 0, clientX: 480 * px });
    expect(selectActiveChat(store.getState())!.draftReferences.map((r) => r.target)).toEqual([{ kind: "clip", clipId: "c-product", label: "product.mp4", trackRef: "V2", start: 360, end: 600 }]);
    expect(store.getState().selectedKey).toBeNull();
  });

  it("selects a key for Properties and moves the playhead to it on a click", async () => {
    const { store, user } = await setup();
    await animate(store);
    await user.click(screen.getByRole("button", { name: "Show keyframes on V2" }));
    const k = screen.getByRole("slider", { name: "Scale keyframe at 0:16" });
    fireEvent.pointerDown(k, { button: 0, pointerId: 1, clientX: 200 });
    fireEvent.pointerUp(k, { pointerId: 1, clientX: 200 });
    expect(store.getState().selectedKey).toEqual({ clipId: "c-product", target: { property: "scale" }, at: 120 });
    expect(store.getState().selectedClipIds).toEqual(["c-product"]);
    expect(store.getState().frame).toBe(480);
    expect(k).toHaveAttribute("aria-valuetext", "0:16, 38%");
    expect(k).toHaveAttribute("data-selected");
  });

  it("retimes a key by dragging, keeping its value, as one edit: 0:16 → 0:15, Blur keys unchanged (60722)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    const k = screen.getByRole("slider", { name: "Scale keyframe at 0:16" });
    const ppf = parseFloat(k.parentElement!.style.left) / 480;
    const blur = keyframesOf(product(store), radiusTarget("fx1"));
    fireEvent.pointerDown(k, { button: 0, pointerId: 1, clientX: 500 });
    fireEvent.pointerMove(k, { pointerId: 1, clientX: 500 - 30 * ppf });
    expect(k).toHaveAttribute("aria-valuetext", "0:15, 38%");
    // Said by the pointer, to the frame, while it moves.
    expect(screen.getByRole("status")).toHaveTextContent("0:15.0038%");
    expect(keyframesOf(product(store), { property: "scale" })[1]?.at).toBe(120);
    fireEvent.pointerUp(k, { pointerId: 1, clientX: 500 - 30 * ppf });
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })).toEqual([
      { at: 6, value: 30, ease: "linear" },
      { at: 90, value: 38, ease: "linear" },
    ]));
    expect(keyframesOf(product(store), radiusTarget("fx1"))).toEqual(blur);
    expect(store.getState().toast?.text).toBe("Moved the Scale keyframe to 0:15");
    expect(store.getState().selectedKey).toEqual({ clipId: "c-product", target: { property: "scale" }, at: 90 });
    await act(() => store.getState().undo());
    expect(keyframesOf(product(store), { property: "scale" })[1]?.at).toBe(120);
  });

  it("steps a key a frame with the arrow keys, and won't drop it on another", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    const k = screen.getByRole("slider", { name: "Scale keyframe at 0:12" });
    k.focus();
    fireEvent.keyDown(k, { key: "ArrowRight" });
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })[0]?.at).toBe(7));
    // The same element, still focused, takes the next step (review P1: it used to remount and lose focus).
    expect(k).toBeInTheDocument();
    expect(k).toHaveFocus();
    fireEvent.keyDown(k, { key: "ArrowRight" });
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })[0]?.at).toBe(8));
    await act(() => store.getState().edit({ type: "moveKeyframe", clipId: "c-product", target: { property: "scale" }, from: 8, to: 7 }, "x"));
    await act(() => store.getState().edit({ type: "moveKeyframe", clipId: "c-product", target: { property: "scale" }, from: 120, to: 8 }, "x"));
    fireEvent.keyDown(screen.getAllByRole("slider", { name: "Scale keyframe at 0:12" })[0]!, { key: "ArrowRight" });
    expect(store.getState().toast?.text).toBe("There’s already a Scale keyframe at 0:12.");
  });

  it("keeps showing a key a trim left outside the clip, dimmed, so it can be moved back", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    // Trim 3 s off the 8 s clip: the Blur key at 0:17 (150 frames in) is now just past its end.
    await act(() => store.getState().edit({ type: "trim", clipId: "c-product", edge: "end", delta: -90 }, "x"));
    expect(screen.getByRole("slider", { name: "Blur · Radius keyframe at 0:17" })).toHaveAttribute("data-outside");
    expect(screen.getByRole("slider", { name: "Scale keyframe at 0:16" })).not.toHaveAttribute("data-outside");
  });

  it("moves a key outside the clip onto it, at the nearer edge when it would stop short (review P2, L20)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    // A 140-frame clip: the Blur key at 150 is 10 frames past its end.
    await act(() => store.getState().edit({ type: "trim", clipId: "c-product", edge: "end", delta: -100 }, "x"));
    const blurAt = () => keyframesOf(product(store), radiusTarget("fx1")).map((k) => k.at);
    const k = () => screen.getByRole("slider", { name: /^Blur · Radius keyframe at 0:17/ });
    const ppf = parseFloat(k().parentElement!.style.left) / 510;
    // A press that moves a pixel, under half a frame, is a click: the key stays and the playhead goes to it.
    const nudge = Math.min(1, ppf * 0.4);
    fireEvent.pointerDown(k(), { button: 0, pointerId: 1, clientX: 500 });
    fireEvent.pointerMove(k(), { pointerId: 1, clientX: 500 + nudge });
    fireEvent.pointerUp(k(), { pointerId: 1, clientX: 500 + nudge });
    expect(blurAt()).toEqual([30, 150]);
    expect(store.getState().frame).toBe(510);
    // Right would take it further out: nothing. Left lands it on the clip's edge in one press (the engine takes no
    // time outside the clip).
    fireEvent.keyDown(k(), { key: "ArrowRight" });
    expect(blurAt()).toEqual([30, 150]);
    fireEvent.keyDown(k(), { key: "ArrowLeft" });
    await waitFor(() => expect(blurAt()).toEqual([30, 140]));
  });

  it("drags a key outside part of the way in onto the clip's edge, and saves it (L20)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    // A 6 s clip with the Blur key at 7 s (210 frames in): key the 8 s clip at 210, then trim it to 6 s.
    await act(() => store.getState().edit({ type: "keyframe", clipId: "c-product", target: radiusTarget("fx1"), at: 210, set: { value: 12 } }, "x"));
    await act(() => store.getState().edit({ type: "trim", clipId: "c-product", edge: "end", delta: -60 }, "x"));
    const blurAt = () => keyframesOf(product(store), radiusTarget("fx1")).map((k) => k.at);
    expect(blurAt()).toContain(210);
    const k = screen.getByRole("slider", { name: /^Blur · Radius keyframe at 0:19/ });
    const ppf = parseFloat(k.parentElement!.style.left) / (360 + 210);
    fireEvent.pointerDown(k, { button: 0, pointerId: 1, clientX: 500 });
    fireEvent.pointerMove(k, { pointerId: 1, clientX: 500 - 20 * ppf });
    fireEvent.pointerUp(k, { pointerId: 1, clientX: 500 - 20 * ppf });
    await waitFor(() => expect(blurAt()).toContain(180));
    expect(blurAt()).not.toContain(210);
    expect(blurAt()).not.toContain(190);
  });

  it("removes the focused key on Delete, and leaves the clip (review)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    const k = screen.getByRole("slider", { name: "Scale keyframe at 0:16" });
    act(() => k.focus());
    fireEvent.keyDown(k, { key: "Delete" });
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" }).map((x) => x.at)).toEqual([6]));
    expect(product(store)).toBeDefined();
    expect(store.getState().toast?.text).toBe("Removed the Scale keyframe at 0:16");
    fireEvent.keyDown(screen.getByRole("slider", { name: /^Scale keyframe at 0:12/ }), { key: "Backspace" });
    await waitFor(() => expect(product(store).keyframes?.some((t) => t.property === "scale")).toBeFalsy());
    expect(product(store)).toBeDefined();
  });

  it("moves focus and selection on after a Delete, so the next Delete never takes the clip; a held Delete does nothing (review)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    const scale = () => keyframesOf(product(store), { property: "scale" }).map((x) => x.at);
    const last = screen.getByRole("slider", { name: "Scale keyframe at 0:16" });
    act(() => last.focus());
    fireEvent.keyDown(last, { key: "Delete", repeat: true });
    expect(scale()).toEqual([6, 120]);
    // The last-indexed key goes: focus and selection move to the one before it.
    fireEvent.keyDown(last, { key: "Delete" });
    await waitFor(() => expect(scale()).toEqual([6]));
    await waitFor(() => expect(document.activeElement).toHaveAttribute("aria-valuenow", "6"));
    expect(store.getState().selectedKey).toEqual({ clipId: "c-product", target: { property: "scale" }, at: 6 });
    // The lane's only key goes: focus moves to the lanes and nothing stays selected.
    fireEvent.keyDown(document.activeElement!, { key: "Delete" });
    await waitFor(() => expect(scale()).toEqual([]));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("group", { name: "Keyframes on V2" })));
    expect(store.getState().selectedKey).toBeNull();
    fireEvent.keyDown(document.activeElement!, { key: "Delete" });
    await new Promise((r) => setTimeout(r, 50));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(true);
  });

  it("never takes focus from a click on a lane label, so Delete still removes the selected clip (review)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    act(() => store.getState().selectClips(["c-product"]));
    const group = screen.getByRole("group", { name: "Keyframes on V2" });
    // jsdom moves no focus on mousedown: a click focuses the group only if its mousedown isn't prevented.
    expect(fireEvent.mouseDown(within(group).getByText("Scale"))).toBe(false);
    expect(fireEvent.mouseDown(group)).toBe(false);
    expect(fireEvent.mouseDown(within(group).getAllByRole("slider")[0]!)).toBe(true);
    fireEvent.keyDown(document.body, { key: "Delete" });
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(false));
  });

  it("drops a diamond's focus on a click on a label or blank lane, so Delete removes the clip, not the key (review)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    act(() => store.getState().selectClips(["c-product"]));
    const group = screen.getByRole("group", { name: "Keyframes on V2" });
    const keys = keyframesOf(product(store), { property: "scale" }).length;
    act(() => within(group).getAllByRole("slider")[0]!.focus());
    fireEvent.mouseDown(within(group).getByText("Scale"));
    expect(document.activeElement).toBe(document.body);
    act(() => within(group).getAllByRole("slider")[0]!.focus());
    fireEvent.mouseDown(group);
    expect(document.activeElement).toBe(document.body);
    expect(keyframesOf(product(store), { property: "scale" })).toHaveLength(keys);
    fireEvent.keyDown(document.body, { key: "Delete" });
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(false));
  });

  it("keeps the arrow keys on the dragged key after a drag that passes another (review)", async () => {
    const { store } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    const k = screen.getAllByRole("slider", { name: /^Scale keyframe at 0:12/ })[0]!;
    const ppf = parseFloat(k.parentElement!.style.left) / 366;
    act(() => k.focus());
    fireEvent.pointerDown(k, { button: 0, pointerId: 1, clientX: 100 });
    fireEvent.pointerMove(k, { pointerId: 1, clientX: 100 + 124 * ppf });
    fireEvent.pointerUp(k, { pointerId: 1, clientX: 100 + 124 * ppf });
    const scale = () => keyframesOf(product(store), { property: "scale" }).map((x) => x.at);
    await waitFor(() => expect(scale()).toEqual([120, 130]));
    await waitFor(() => expect(document.activeElement).toHaveAttribute("aria-valuenow", "130"));
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    await waitFor(() => expect(scale()).toEqual([120, 131]));
  });

  it("shows keys too close together as one band, which zooms in to them; the one in hand stays", async () => {
    expect(crowds([0, 5, 10, 15, 60, 65, 70], 1)).toEqual([[0, 3]]); // three are few enough to draw
    expect(crowds([0, 5, 10, 15], 2)).toEqual([]);
    const { store, user } = await setup();
    await animate(store);
    act(() => store.getState().toggleKeyLanes("t-v2"));
    for (const at of [125, 130, 135, 140]) await act(() => store.getState().edit({ type: "keyframe", clipId: "c-product", target: { property: "scale" }, at, set: { value: 40 } }, "x"));
    const band = screen.getByRole("button", { name: "5 Scale keyframes from 0:16 to 0:16. Zoom in to see each one" });
    expect(screen.getAllByRole("slider", { name: /^Scale/ })).toHaveLength(1);
    act(() => store.getState().selectKey({ clipId: "c-product", target: { property: "scale" }, at: 130 }));
    expect(screen.getAllByRole("slider", { name: /^Scale/ })).toHaveLength(2);
    act(() => band.focus());
    await user.keyboard("{Enter}");
    expect(store.getState().frame).toBe(480);
    expect(screen.queryByRole("button", { name: /Scale keyframes from/ })).toBeNull();
    expect(screen.getAllByRole("slider", { name: /^Scale/ })).toHaveLength(6);
  });

  it("is memoised, so playback ticks don't redraw the lanes", () => {
    expect((KeyLanes as unknown as { $$typeof: symbol }).$$typeof).toBe(Symbol.for("react.memo"));
  });
});
