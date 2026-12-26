import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { keyframesOf, radiusTarget } from "../../../domain/properties";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../PropertiesPanel";

vi.setConfig({ testTimeout: 20_000 });

// product.mp4 on V2 from 0:12 (frame 360), 8 s, at X 520 and 38%.
async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  act(() => store.getState().selectClips(["c-product"]));
  act(() => store.getState().seek(360));
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const product = (store: Store) => store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!;
const field = (name: string) => screen.getByRole("textbox", { name });
const type = async (user: ReturnType<typeof userEvent.setup>, name: string, text: string) => {
  await user.clear(field(name));
  await user.type(field(name), `${text}{Enter}`);
};

describe("Transform and keyframes in Properties (17F)", () => {
  it("shows the transform at the playhead, with Scale's size in pixels", async () => {
    await setup();
    expect(field("Position X in pixels")).toHaveValue("520");
    expect(field("Position Y in pixels")).toHaveValue("0");
    expect(field("Scale in percent")).toHaveValue("38");
    expect(screen.getByTitle("730 × 410 px")).toContainElement(field("Scale in percent"));
    expect(field("Rotation in degrees")).toHaveValue("0");
    expect(screen.getByRole("slider", { name: "Opacity" })).toHaveValue("100");
  });

  it("types a value without keys as the clip's own value, one edit", async () => {
    const { store, user } = await setup();
    await type(user, "Rotation in degrees", "\u221215");
    await waitFor(() => expect(product(store).transform?.rotation).toBe(-15));
    expect(store.getState().toast?.text).toBe("Set Rotation on product.mp4 to \u221215°");
    expect(field("Rotation in degrees")).toHaveValue("\u221215");
  });

  it("adds keys with the diamond, edits them at the playhead, steps between them and sets incoming easing", async () => {
    const { store, user } = await setup();
    act(() => store.getState().seek(366));
    await user.click(screen.getByRole("button", { name: "Add a Scale keyframe at 0:12" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })).toEqual([{ at: 6, value: 38, ease: "linear" }]));
    expect(screen.getByRole("group", { name: "Scale keyframe at 0:12" })).toHaveTextContent("Key 1 of 1");
    // 0:16: a second key, then a typed value lands on it.
    act(() => store.getState().seek(480));
    await user.click(screen.getByRole("button", { name: "Add a Scale keyframe at 0:16" }));
    await type(user, "Scale in percent", "45");
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" }).map((k) => k.value)).toEqual([38, 45]));
    expect(product(store).transform?.scale).toBe(38);
    const card = screen.getByRole("group", { name: "Scale keyframe at 0:16" });
    expect(card).toHaveTextContent("Key 2 of 2");
    // The strip fills from the key before to the selected one, with the playhead over it.
    const pct = (el: HTMLElement, side: "left" | "width") => parseFloat(el.style[side].replace("calc(", ""));
    const fill = card.querySelector<HTMLElement>('[class*="keyFill"]')!;
    expect(pct(fill, "left")).toBeCloseTo((6 / 239) * 100, 3);
    expect(pct(fill, "width")).toBeCloseTo(((120 - 6) / 239) * 100, 3);
    expect(pct(card.querySelector<HTMLElement>('[class*="keyPlayhead"]')!, "left")).toBeCloseTo((120 / 239) * 100, 3);
    await user.click(within(card).getByRole("radio", { name: "Smooth" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })[1]).toMatchObject({ at: 120, value: 45, ease: "smooth" }));
    expect(store.getState().toast?.text).toBe("Set the Scale keyframe at 0:16 to Smooth");
    // Previous: the first key, and the playhead goes to it.
    await user.click(within(card).getByRole("button", { name: "Previous keyframe" }));
    expect(store.getState().selectedKey).toEqual({ clipId: "c-product", target: { property: "scale" }, at: 6 });
    expect(store.getState().frame).toBe(366);
    expect(field("Scale in percent")).toHaveValue("38");
    const first = screen.getByRole("group", { name: "Scale keyframe at 0:12" });
    expect(within(first).getByRole("radio", { name: "Linear" })).toHaveAttribute("aria-checked", "true");
    await user.click(within(first).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })).toHaveLength(1));
    expect(screen.queryByRole("group", { name: /Scale keyframe/ })).toBeNull();
  });

  it("offers Hold only with an engine that knows it, and draws it as a step", async () => {
    const { store, user } = await setup();
    act(() => store.getState().seek(366));
    await user.click(screen.getByRole("button", { name: "Add a Scale keyframe at 0:12" }));
    const card = await screen.findByRole("group", { name: "Scale keyframe at 0:12" });
    const names = () => within(card).getAllByRole("radio").map((r) => r.textContent);
    expect(names()).toEqual(["Linear", "Smooth", "Ease out", "Ease in", "Hold"]);
    expect(within(card).getByRole("radio", { name: "Hold" }).querySelector("path")).toHaveAttribute("d", "M3 23H31V7");
    await user.click(within(card).getByRole("radio", { name: "Hold" }));
    await waitFor(() => expect(keyframesOf(product(store), { property: "scale" })[0]).toMatchObject({ ease: "hold" }));
    expect(within(card).getByRole("radio", { name: "Hold" })).toHaveAttribute("aria-checked", "true");
    // An older engine: one an agent set still shows itself, and once it is another it is gone.
    const { client } = store.getState();
    const can = client.unsupported.bind(client);
    client.unsupported = (cap) => (cap === "heldKeys" ? "Too old." : can(cap));
    await user.click(within(card).getByRole("radio", { name: "Smooth" }));
    await waitFor(() => expect(names()).toEqual(["Linear", "Smooth", "Ease out", "Ease in"]));
  });

  it("keys Position's X and Y with one diamond, as one edit each way", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Add a Position keyframe at 0:12" }));
    // One Position key holds X and Y, as the contract's position property does.
    await waitFor(() => expect(keyframesOf(product(store), { property: "position" })).toEqual([{ at: 0, value: { x: 520, y: 0 }, ease: "linear" }]));
    await user.click(screen.getByRole("button", { name: "Remove the Position keyframe at 0:12" }));
    await waitFor(() => expect(product(store).keyframes).toBeUndefined());
    await act(() => store.getState().undo());
    expect(keyframesOf(product(store), { property: "position" })).toHaveLength(1);
  });

  it("keys a Blur radius, and a typed radius then sets the key at the playhead", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx1", effect: "blur", radius: 12 } }, "x"));
    await user.click(screen.getByRole("button", { name: /^Effects/ }));
    act(() => store.getState().seek(390));
    await user.click(screen.getByRole("button", { name: "Add a Blur radius keyframe at 0:13" }));
    await waitFor(() => expect(keyframesOf(product(store), radiusTarget("fx1"))).toEqual([{ at: 30, value: 12, ease: "linear" }]));
    await type(user, "Blur radius in pixels", "30");
    await waitFor(() => expect(keyframesOf(product(store), radiusTarget("fx1"))[0]?.value).toBe(30));
    expect(product(store).effects?.[0]?.radius).toBe(12);
    expect(screen.getByRole("group", { name: "Blur radius keyframe at 0:13" })).toHaveTextContent("Key 1 of 1");
  });

  it("can't key off the clip, and says why when the track is locked", async () => {
    const { store } = await setup();
    act(() => store.getState().seek(100));
    expect(screen.getByRole("button", { name: "Add a Scale keyframe at 0:03" })).toBeDisabled();
    await act(() => store.getState().edit({ type: "track", trackId: "t-v2", patch: { locked: true } }, "x"));
    expect(field("Scale in percent")).toBeDisabled();
    expect(screen.getAllByText("product.mp4 is on a locked track.").length).toBeGreaterThan(0);
  });

  it("saves what is typed at the frame it was begun on, wherever the playhead goes before it is saved", async () => {
    const { store, user } = await setup();
    const scale = { property: "scale" } as const;
    await act(async () => void (await store.getState().edit({ type: "keyframe", clipId: "c-product", target: scale, at: 2, set: { value: 100, ease: "linear" } }, "Key")));
    act(() => store.getState().seek(362));
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "150");
    // The ruler moves the playhead as it is pressed, before the field is left.
    act(() => store.getState().seek(386));
    await user.tab();
    await waitFor(() => expect(keyframesOf(product(store), scale)).toEqual([{ at: 2, value: 150, ease: "linear" }]));
    // The blur's radius too.
    await act(async () => void (await store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "b1", effect: "blur", radius: 5 } }, "Blur")));
    await user.click(screen.getByRole("button", { name: /^Effects/ }));
    await act(async () => void (await store.getState().edit({ type: "keyframe", clipId: "c-product", target: radiusTarget("b1"), at: 26, set: { value: 5, ease: "linear" } }, "Key")));
    await user.clear(field("Blur radius in pixels"));
    await user.type(field("Blur radius in pixels"), "9");
    act(() => store.getState().seek(400));
    await user.tab();
    await waitFor(() => expect(keyframesOf(product(store), radiusTarget("b1"))).toMatchObject([{ at: 26, value: 9 }]));
  });

  it("keeps one decimal, and an input method's Escape is its own", async () => {
    const { store, user } = await setup();
    await type(user, "Scale in percent", "33.5");
    await waitFor(() => expect(product(store).transform?.scale).toBe(33.5));
    expect(field("Scale in percent")).toHaveValue("33.5");
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "70");
    fireEvent.keyDown(field("Scale in percent"), { key: "Escape", isComposing: true });
    expect(field("Scale in percent")).toHaveValue("70");
    fireEvent.keyDown(field("Scale in percent"), { key: "Escape" });
    expect(field("Scale in percent")).toHaveValue("33.5");
  });

  it("keeps what is typed while something is picked for the agent, and saves it into no other project", async () => {
    const { store, user } = await setup();
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "70");
    act(() => store.setState({ picking: { kind: "clip" } as never }));
    await user.tab();
    expect(await screen.findByRole("alert")).toHaveTextContent("Finish or cancel picking for the chat");
    expect(field("Scale in percent")).toHaveValue("70");
    act(() => store.setState({ picking: null }));
    // Another project that has a clip of the same name.
    const edits = vi.spyOn(store.getState().client, "applyEdit");
    const p = store.getState().project!;
    await act(async () => store.setState({ project: { ...p, id: "another", sequence: { ...p.sequence, clips: [] } } }));
    await waitFor(() => expect(store.getState().toast?.text).toBe("“70” wasn’t saved. Its project was closed first."));
    expect(edits).not.toHaveBeenCalled();
  });

  it("names an easing only the agent sets, and changes it to one of the others", async () => {
    const { store, user } = await setup();
    const scale = { property: "scale" } as const;
    await act(async () => void (await store.getState().edit({ type: "keyframe", clipId: "c-product", target: scale, at: 0, set: { value: 100, ease: "spring" } }, "Key")));
    act(() => store.getState().selectKey({ clipId: "c-product", target: scale, at: 0 }));
    expect(screen.getAllByRole("radio").map((r) => r.textContent)).toEqual(["Linear", "Smooth", "Ease out", "Ease in", "Hold", "Spring"]);
    expect(screen.getByRole("radio", { name: "Spring" })).toHaveAttribute("aria-checked", "true");
    await user.click(screen.getByRole("radio", { name: "Smooth" }));
    await waitFor(() => expect(keyframesOf(product(store), scale)[0]?.ease).toBe("smooth"));
    expect(screen.queryByRole("radio", { name: "Spring" })).toBeNull();
  });

  it("resets the transform from the head's menu", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "More for product.mp4" }));
    await user.click(screen.getByRole("menuitem", { name: "Reset transform" }));
    await waitFor(() => expect(product(store).transform).toBeUndefined());
    expect(screen.queryByRole("menu")).toBeNull();
    expect(screen.getByRole("button", { name: "More for product.mp4" })).toHaveFocus();
  });

  it("saves what is typed, and waits for it, when the app closes", async () => {
    const { store, user } = await setup();
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "70");
    await act(async () => expect(await store.getState().settle()).toBeNull());
    expect(product(store).transform?.scale).toBe(70);
  });

  it("says what can't be saved, but not what is being saved just now", async () => {
    const { store, user } = await setup();
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "80");
    // Leaving the field saves it; the app asks before that is through.
    act(() => field("Scale in percent").blur());
    await act(async () => expect(await store.getState().settle()).toBeNull());
    expect(product(store).transform?.scale).toBe(80);
    await user.clear(field("Scale in percent"));
    await user.type(field("Scale in percent"), "wide");
    await act(async () => expect(await store.getState().settle()).toBe("wide"));
    expect(product(store).transform?.scale).toBe(80);
  });
});
