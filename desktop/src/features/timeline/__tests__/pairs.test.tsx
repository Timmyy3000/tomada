import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { linkWords, pairPlan } from "../../../domain/pairs";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { Timeline } from "../Timeline";

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  const clip = (id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!;
  return { store, user: userEvent.setup({ delay: null }), clip, seq: () => store.getState().project!.sequence };
}
const box = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const chained = (id: string) => !!box(id).querySelector("[data-linked]");
const ctrlL = () => act(async () => void fireEvent.keyDown(document.body, { key: "l", ctrlKey: true }));

describe("a clip and its sound", () => {
  it("both show a chain while either is pointed at, or they are selected; a clip by itself has none", async () => {
    const { store } = await setup();
    expect(chained("c-interview")).toBe(false);
    fireEvent.pointerEnter(box("c-interview-a"));
    expect([chained("c-interview"), chained("c-interview-a"), chained("c-street")]).toEqual([true, true, false]);
    fireEvent.pointerLeave(box("c-interview-a"));
    expect(chained("c-interview")).toBe(false);
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    expect([chained("c-interview"), chained("c-interview-a")]).toEqual([true, true]);
    expect(box("c-interview").getAttribute("aria-label")).toContain("linked to its sound");
  });

  it("are separated from Properties without moving, then each goes by itself; one undo joins them", async () => {
    const { store, user, clip } = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    const was = clip("c-interview").start;
    expect(screen.getByText("on A1")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Separate" }));
    await waitFor(() => expect(clip("c-interview").linkId).toBeUndefined());
    expect([clip("c-interview").start, clip("c-interview-a").start]).toEqual([was, was]);
    expect(store.getState().selectedClipIds).toEqual(["c-interview"]);
    expect(screen.queryByRole("button", { name: "Separate" })).toBeNull();
    // The button is gone: whoever pressed it by key goes on from the clip.
    await waitFor(() => expect(box("c-interview").contains(document.activeElement)).toBe(true));
    await act(async () => void (await store.getState().edit({ type: "move", clipIds: ["c-interview-a"], delta: 6 }, "Moved", "Move")));
    expect([clip("c-interview").start, clip("c-interview-a").start]).toEqual([was, was + 6]);
    await act(async () => void (await store.getState().undo()));
    await act(async () => void (await store.getState().undo()));
    expect(clip("c-interview").linkId).toBe(clip("c-interview-a").linkId);
    expect(clip("c-interview").linkId).toBeDefined();
  });

  it("are linked again at the distance they have, with Link them or Ctrl+L", async () => {
    const { store, user, clip } = await setup();
    act(() => store.getState().selectClips(["c-interview"]));
    await ctrlL();
    expect(clip("c-interview").linkId).toBeUndefined();
    await act(async () => void (await store.getState().edit({ type: "move", clipIds: ["c-interview-a"], delta: 6 }, "Moved", "Move")));
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await user.click(screen.getByRole("button", { name: "Link them" }));
    await waitFor(() => expect(clip("c-interview").linkId).toBeDefined());
    expect(clip("c-interview-a").start - clip("c-interview").start).toBe(6);
    await ctrlL();
    expect(clip("c-interview").linkId).toBeUndefined();
  });

  it("says what a clip is linked to: its sound, its picture, or how many others", async () => {
    const { seq } = await setup();
    const words = (link: string[]) => linkWords({ ...seq(), clips: seq().clips.map(({ linkId: _was, ...c }) => (link.includes(c.id) ? { ...c, linkId: "l" } : c)) });
    expect([...words(["c-interview", "c-interview-a"]).values()].sort()).toEqual(["linked to its picture", "linked to its sound"]);
    expect(words(["c-street", "c-beach"]).get("c-beach")).toBe("linked to another clip");
    expect(words(["c-interview", "c-interview-a", "c-music"]).get("c-music")).toBe("linked to 2 other clips");
    expect(words(["c-street"]).size).toBe(0);
  });

  it("says what to select when there is nothing to separate or link", async () => {
    const { store, seq } = await setup();
    act(() => store.getState().selectClips(["c-street"]));
    await ctrlL();
    expect(store.getState().toast?.text).toMatch(/^Select a clip with its sound/);
    expect(pairPlan(seq(), ["c-street", "c-beach"])).toBeNull();
    expect(pairPlan(seq(), ["c-music", "c-street"])).toMatchObject({ linked: true, ids: ["c-street", "c-music"] });
  });

  it("offers none of it with an engine that can't keep links", async () => {
    const client = new FixtureClient();
    client.unsupported = (cap) => (cap === "link" ? "too old" : null);
    const { store } = await setup(client);
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    expect(screen.queryByRole("button", { name: "Separate" })).toBeNull();
  });
});
