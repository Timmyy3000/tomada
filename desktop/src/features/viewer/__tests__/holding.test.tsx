import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { EnginePicture } from "../../../adapter/engine/engineClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";

/** The viewer on a project with a word over all of it, which only the engine can draw; its stretches only end when stopped. */
async function shown(frame: EnginePicture["frame"], layers: object[] = [{ id: "t", kind: "text", text: "Words" }]) {
  const stretch = vi.fn<EnginePicture["stretch"]>((_from, _to, _key, signal) => new Promise((_done, stopped) => signal.addEventListener("abort", () => stopped(new Error("cancelled")))));
  const engine: EnginePicture = {
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] }, layers },
    fps: { n: 30n, d: 1n },
    frame,
    stretch,
    drawn: async () => new Map(),
    room: async () => ({ removed: [], fits: true }),
    prune: async () => {},
  };
  const client = new FixtureClient() as FixtureClient & { enginePicture: () => EnginePicture };
  client.enginePicture = () => engine;
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const { container } = render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  return {
    store,
    stretch,
    still: () => container.querySelector("img[src^=still]")?.getAttribute("src"),
    /** The footage on screen, not what waits hidden for its cut. */
    footage: () => [...container.querySelectorAll("video")].filter((v) => v.getAttribute("src") && v.style.opacity !== "0"),
  };
}

it("playing over what isn't drawn yet shows the last right picture, never the footage without its words", async () => {
  const { store, still, footage } = await shown(async (f) => `still-${f}.png`);
  await vi.waitFor(() => expect(still()).toMatch(/^still-0\.png/));
  act(() => store.setState({ playing: true, frame: 40 }));
  expect(still()).toMatch(/^still-0\.png/);
  // No footage plays under it, or in its place.
  expect(footage()).toEqual([]);
  expect(screen.getByText("Preparing preview…")).toBeTruthy();
});

it("prepares nothing while the person is in another window, and goes on when they are back", async () => {
  const { store, still, stretch } = await shown(async (f) => `still-${f}.png`);
  await vi.waitFor(() => expect(stretch).toHaveBeenCalledTimes(1));
  fireEvent.blur(window);
  await vi.waitFor(() => expect(stretch.mock.calls[0]![3].aborted).toBe(true));
  // A paused frame is still drawn: it is what the window shows.
  act(() => store.getState().seek(40));
  await vi.waitFor(() => expect(still()).toMatch(/^still-40\.png/));
  act(() => store.setState({ playing: true }));
  expect(screen.getByText("Preview waits until you’re back in Tomada")).toBeTruthy();
  expect(stretch).toHaveBeenCalledTimes(1);
  fireEvent.focus(window);
  expect(screen.getByText("Preparing preview…")).toBeTruthy();
});

it("draws only the frame under the playhead while it is dragged, and goes on ahead once it stands", async () => {
  const frame = vi.fn(async (f: number) => `still-${f}.png`);
  const { store, still, stretch } = await shown(frame);
  for (const f of [10, 20, 30]) {
    act(() => store.getState().seek(f));
    await vi.waitFor(() => expect(still()).toMatch(new RegExp(`^still-${f}\\.png`)));
  }
  expect(stretch).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(stretch).toHaveBeenCalledTimes(1), { timeout: 2000 });
});

it("keeps the last picture over footage that hasn't loaded yet", async () => {
  // Words for the first second only; after it the viewer plays the footage itself.
  let answer = true;
  const { store, still } = await shown(async (f) => (answer ? `still-${f}.png` : new Promise(() => {})), [{ id: "t", kind: "text", text: "Words", start: "0", duration: "1" }]);
  await vi.waitFor(() => expect(still()).toMatch(/^still-0\.png/));
  answer = false;
  act(() => store.getState().seek(200));
  expect(still()).toMatch(/^still-0\.png/);
  expect(screen.getByText("Loading the picture…")).toBeTruthy();
});

it("plays backwards by single frames, the newest place first, and says when footage under an old picture still loads", async () => {
  const frame = vi.fn(async (f: number) => `still-${f}.png`);
  const { store, still, stretch } = await shown(frame);
  await vi.waitFor(() => expect(still()).toMatch(/^still-0\.png/));
  act(() => store.setState({ frame: 90 }));
  await vi.waitFor(() => expect(still()).toMatch(/^still-90\.png/));
  fireEvent.keyDown(window, { key: "j" });
  expect(store.getState().playing).toBe(true);
  // It goes on back from each place by itself, so a slow machine first draws one a little before it.
  const at = () => Number(/^still-(\d+)\./.exec(still()!)![1]);
  act(() => store.setState({ frame: 80 }));
  await vi.waitFor(() => expect(at()).toBeLessThanOrEqual(80));
  act(() => store.setState({ frame: 300 }));
  await vi.waitFor(() => expect(at()).toBeGreaterThan(90));
  expect(at()).toBeLessThanOrEqual(300);
  expect(stretch).not.toHaveBeenCalled();
});

it("keeps the last picture under the first prepared one until that has been there a moment: no black between", async () => {
  const { store, still, stretch, footage } = await shown(async (f) => `still-${f}.png`);
  stretch.mockImplementation(async (from) => `part-${from}.mp4`);
  await vi.waitFor(() => expect(still()).toMatch(/^still-0\.png/));
  await vi.waitFor(() => expect(stretch).toHaveBeenCalled(), { timeout: 2000 });
  act(() => store.setState({ playing: true }));
  const under = () => document.querySelector("[data-under]")?.getAttribute("src");
  await vi.waitFor(() => expect(footage()[0]?.getAttribute("src")).toMatch(/^part-0\.mp4/));
  expect(under()).toMatch(/^still-0\.png/);
  const video = footage()[0]!;
  Object.defineProperty(video, "readyState", { value: 4, configurable: true });
  fireEvent.loadedData(video);
  // It says it has a frame: not yet on screen.
  expect(under()).toMatch(/^still-0\.png/);
  await vi.waitFor(() => expect(under()).toBeUndefined());
});
