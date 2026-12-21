import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";

/*
 * 0046 device change on the default (element) route: an element joined to the closed context can't join the new one,
 * so the viewer makes every pooled element again, and a play in progress starts again on the new context.
 */
const out = vi.hoisted(() => ({ epoch: 0, listeners: new Set<() => void>() }));
vi.mock("../mixer", async (orig) => ({
  ...(await orig<object>()),
  outputEpoch: () => out.epoch,
  onOutputChange: (f: () => void) => {
    out.listeners.add(f);
    return () => out.listeners.delete(f);
  },
}));
/** What the mixer's reopen does: a new epoch, then every listener. */
const outputChanged = () =>
  act(() => {
    out.epoch++;
    for (const f of [...out.listeners]) f();
  });

const FPS = 30;

beforeEach(() => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  const paused = new WeakMap<HTMLMediaElement, boolean>();
  vi.spyOn(HTMLMediaElement.prototype, "paused", "get").mockImplementation(function (this: HTMLMediaElement) {
    return paused.get(this) ?? true;
  });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
    paused.set(this, false);
    return Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    paused.set(this, true);
  });
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
});
afterEach(() => vi.restoreAllMocks());

describe("viewer after an output device change", () => {
  it("makes every sound and picture element again, and a play in progress plays on", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    const before = [...document.querySelectorAll("audio, video")];
    expect(before.length).toBeGreaterThan(0);

    outputChanged();
    const after = [...document.querySelectorAll("audio, video")];
    expect(after).toHaveLength(before.length);
    expect(after.some((el) => before.includes(el))).toBe(false);

    await act(async () => {
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(store.getState().playing).toBe(true);
    const sound = [...document.querySelectorAll("audio")].find((a) => a.getAttribute("src"));
    expect(sound?.paused).toBe(false);
  });

  it("leaves a paused viewer paused", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    outputChanged();
    await act(async () => {
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(store.getState().playing).toBe(false);
  });
});
