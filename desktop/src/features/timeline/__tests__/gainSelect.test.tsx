import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

/*
 * L20 review: a plain click on a clip's volume line selects it as a click on its body does. A clip already in a
 * multi-selection keeps the selection; one outside it becomes the selection.
 */
async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const { container } = render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  const click = (clipId: string) => {
    // It is there while the clip is pointed at.
    const clip = container.querySelector(`[data-clip-id="${clipId}"]`)!;
    fireEvent.pointerEnter(clip);
    const line = container.querySelector(`[data-clip-id="${clipId}"] [data-gain="clip"]`)!;
    fireEvent.pointerDown(line, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerUp(line, { clientX: 100, clientY: 100, pointerId: 1 });
  };
  return { store, click };
}

describe("the volume line", () => {
  it("is drawn only on a sound clip that is pointed at or selected", async () => {
    const { store } = await setup();
    const clip = (id: string) => document.querySelector(`[data-clip-id="${id}"]`)!;
    const lines = () => document.querySelectorAll('[data-gain="clip"]').length;
    expect(lines()).toBe(0);
    fireEvent.pointerEnter(clip("c-music"));
    expect(clip("c-music").querySelector('[data-gain="clip"]')).not.toBeNull();
    fireEvent.pointerLeave(clip("c-music"));
    expect(lines()).toBe(0);
    act(() => store.getState().selectClips(["c-interview-a"]));
    expect(clip("c-interview-a").querySelector('[data-gain="clip"]')).not.toBeNull();
    expect(lines()).toBe(1);
  });
});

it("a selected sound says beside each level change what it does", async () => {
  const { store } = await setup();
  const p = store.getState().project!;
  const levels = { gainDb: -3, fadeIn: 0, fadeOut: 0, gains: [{ id: "g", offset: 5, duration: 10, gainDb: -6, ramp: 0.5 }, { id: "short", offset: 20, duration: 1, gainDb: 4, ramp: 0.5 }] };
  act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, clips: p.sequence.clips.map((c) => (c.id === "c-music" ? { ...c, levels } : c)) } } }));
  expect(screen.queryByText("\u22126 dB")).toBeNull();
  act(() => store.getState().selectClips(["c-music"]));
  expect(screen.getByText("\u22126 dB")).toBeInTheDocument();
  // No room for one on a change of a second.
  expect(screen.queryByText("+4 dB")).toBeNull();
});

describe("a click on the volume line selects like the clip body", () => {
  it("keeps a multi-selection the clip is in", async () => {
    const { store, click } = await setup();
    act(() => store.getState().selectClips(["c-interview-a", "c-music", "c-whoosh"]));
    click("c-interview-a");
    expect([...store.getState().selectedClipIds].sort()).toEqual(["c-interview-a", "c-music", "c-whoosh"]);
  });

  it("selects a clip outside the selection on its own", async () => {
    const { store, click } = await setup();
    act(() => store.getState().selectClips(["c-interview-a", "c-whoosh"]));
    click("c-music");
    expect(store.getState().selectedClipIds).toEqual(["c-music"]);
  });
});
