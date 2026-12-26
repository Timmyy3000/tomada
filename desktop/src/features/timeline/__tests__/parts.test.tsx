import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { partsOf } from "../../../domain/parts";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { Timeline } from "../Timeline";

const PAIR = ["c-interview", "c-interview-a"];

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  const seq = () => store.getState().project!.sequence;
  const start = (id: string) => seq().clips.find((c) => c.id === id)!.start;
  const key = (k: string, more: object = {}) => act(async () => void fireEvent.keyDown(document.body, { key: k, ...more }));
  const group = async (ids: string[]) => {
    act(() => store.getState().selectClips(ids));
    await key("g", { ctrlKey: true });
    await waitFor(() => expect(partsOf(seq())).toHaveLength(1));
  };
  return { store, seq, start, key, group, user: userEvent.setup({ delay: null }) };
}
const clip = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const bar = () => document.querySelector<HTMLElement>("[data-part-bar]");
const press = async (el: Element, by = 0) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 500 });
  if (by) fireEvent.pointerMove(window, { clientX: 500 + by });
  await act(async () => void fireEvent.pointerUp(window, { clientX: 500 + by }));
};

describe("a part of the film on the timeline", () => {
  it("is made with Ctrl+G, shows as a bar, and is selected as one by any clip in it", async () => {
    const { store, group, seq } = await setup();
    expect(bar()).toBeNull();
    await group(["c-street", ...PAIR]);
    expect(bar()!.getAttribute("aria-label")).toMatch(/^Group 1, group of 2,/);
    expect(store.getState().selectedPart).toBe("Group 1");
    expect(clip("c-street").dataset.part).toBe("true");
    expect(clip("c-beach").dataset.part).toBeUndefined();
    act(() => store.getState().selectClips([]));
    await press(clip("c-street"));
    expect([store.getState().selectedPart, store.getState().selectedClipIds]).toEqual(["Group 1", []]);
    expect(clip(PAIR[1]!).dataset.selected).toBe("true");
    // Alt reaches the one clip.
    fireEvent.pointerDown(clip("c-street"), { button: 0, altKey: true });
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(seq().clips.filter((c) => c.group).map((c) => c.id).sort()).toEqual(["c-interview", "c-interview-a", "c-street"]);
  });

  it("goes inside on a double click, where a clip goes by itself, and out again with Esc", async () => {
    const { store, group, key } = await setup();
    await group(["c-street", ...PAIR]);
    fireEvent.doubleClick(clip("c-interview"));
    expect([store.getState().openedPart, store.getState().selectedClipIds]).toEqual(["Group 1", PAIR]);
    await press(clip("c-street"));
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(bar()).toHaveAttribute("aria-expanded", "true");
    expect([clip("c-beach").dataset.away, clip("c-street").dataset.away]).toEqual(["true", undefined]);
    await key("Escape");
    expect([store.getState().openedPart, store.getState().selectedPart]).toEqual([null, "Group 1"]);
  });

  it("says which clip it follows, and selects that", async () => {
    const { store, group, user, seq } = await setup();
    await group(["c-street", ...PAIR]);
    expect(screen.queryByText("Follows")).toBeNull();
    const path = store.getState().selectedPart!;
    const layerGroups = [{ path, follows: "c-beach" }];
    act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...seq(), layerGroups } } })));
    await user.click(screen.getByText("Follows").parentElement!.querySelector("button")!);
    expect(store.getState().selectedClipIds).toContain("c-beach");
  });

  it("is named, hidden and locked in Properties, and says so when it can't move", async () => {
    const { store, group, user, seq } = await setup();
    await group(["c-street", ...PAIR]);
    const name = screen.getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "Opening{Enter}");
    await waitFor(() => expect(store.getState().selectedPart).toBe("Opening"));
    await user.click(screen.getByRole("switch", { name: "Hide it" }));
    await waitFor(() => expect(partsOf(seq())[0]!.hidden).toBe(true));
    expect(clip("c-street").dataset.away).toBe("true");
    await user.click(screen.getByRole("switch", { name: "Lock it" }));
    await waitFor(() => expect(partsOf(seq())[0]!.locked).toBe(true));
    await press(bar()!, 60);
    expect(store.getState().toast?.text).toMatch(/is locked/);
    // What is inside, and the way to it.
    await user.click(within(screen.getByRole("list", { name: "Inside" })).getByRole("button", { name: /with sound/ }));
    expect([store.getState().openedPart, store.getState().selectedClipIds]).toEqual(["Opening", PAIR]);
    expect(screen.getByText("In the group")).toBeInTheDocument();
  });

  it("moves with all of it, as far as there is room, and undoes as one", async () => {
    const { store, group, start } = await setup();
    await group(["c-beach", "c-music"]);
    const [beach, music] = [start("c-beach"), start("c-music")];
    await press(bar()!, 40);
    await waitFor(() => expect(start("c-beach")).toBeGreaterThan(beach));
    expect(start("c-music") - music).toBe(start("c-beach") - beach);
    await act(async () => void (await store.getState().undo()));
    expect([start("c-beach"), start("c-music")]).toEqual([beach, music]);
  });

  it("is taken apart without anything moving, or deleted with what is in it, which it says", async () => {
    const { store, group, key, seq, start } = await setup();
    const at = start("c-interview");
    await group(["c-street", ...PAIR]);
    await key("G", { ctrlKey: true, shiftKey: true });
    await waitFor(() => expect(partsOf(seq())).toHaveLength(0));
    expect([start("c-interview"), store.getState().selectedClipIds.length]).toEqual([at, 3]);
    await group(["c-street", ...PAIR]);
    await key("Delete");
    await waitFor(() => expect(seq().clips.some((c) => c.id === "c-street" || PAIR.includes(c.id))).toBe(false));
    expect(store.getState().toast?.text).toMatch(/with all 2 things in it/);
  });

  it("has a menu, and a clip outside can go into it", async () => {
    const { store, group, user, seq } = await setup();
    await group(["c-street", ...PAIR]);
    fireEvent.contextMenu(clip("c-street"), { button: 2 });
    const menu = screen.getByRole("menu", { name: "Group 1" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual([expect.stringContaining("Open group"), "Hide", "Lock", expect.stringContaining("Ungroup"), expect.stringContaining("Delete all of it")]);
    await user.click(within(menu).getByRole("menuitem", { name: /Open group/ }));
    expect(store.getState().openedPart).toBe("Group 1");
    act(() => store.getState().selectClips(["c-beach"]));
    await user.click(document.querySelector<HTMLElement>('[aria-haspopup="listbox"][aria-label^="Group"]')!);
    await user.click(screen.getByRole("option", { name: "Group 1" }));
    await waitFor(() => expect(seq().clips.find((c) => c.id === "c-beach")!.group).toBe("Group 1"));
    await user.click(screen.getByRole("button", { name: "Take out" }));
    await waitFor(() => expect(seq().clips.find((c) => c.id === "c-beach")!.group).toBeUndefined());
    // Into one that is hidden it goes out of sight: that is said.
    await act(async () => void (await store.getState().edit({ type: "groupState", path: "Group 1", patch: { hidden: true } }, "Hid", "Hide")));
    await user.click(document.querySelector<HTMLElement>('[aria-haspopup="listbox"][aria-label^="Group"]')!);
    await user.click(screen.getByRole("option", { name: "Group 1" }));
    await waitFor(() => expect(store.getState().toast?.text).toMatch(/in Group 1, which is hidden$/));
  });

  it("isn't offered by an engine that can't", async () => {
    const client = new FixtureClient();
    client.unsupported = (cap) => (cap === "group" ? "too old" : null);
    const { store, key, seq } = await setup(client);
    act(() => store.getState().selectClips(["c-street", ...PAIR]));
    expect(screen.queryByRole("button", { name: "Group" })).toBeNull();
    await key("g", { ctrlKey: true });
    expect(store.getState().toast?.text).toBe("too old");
    expect(partsOf(seq())).toEqual([]);
  });
});
