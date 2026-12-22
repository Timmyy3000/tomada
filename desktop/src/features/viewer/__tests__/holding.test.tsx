import { act, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { EnginePicture } from "../../../adapter/engine/engineClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";

it("playing over what isn't drawn yet shows the last right picture, never the footage without its words", async () => {
  const engine: EnginePicture = {
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] }, layers: [{ id: "t", kind: "text", text: "Words" }] },
    fps: { n: 30n, d: 1n },
    frame: async (f) => `still-${f}.png`,
    stretch: () => new Promise(() => {}),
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
  const still = () => container.querySelector("img[src^=still]")?.getAttribute("src");
  await vi.waitFor(() => expect(still()).toMatch(/^still-0\.png/));
  act(() => store.setState({ playing: true, frame: 40 }));
  expect(still()).toMatch(/^still-0\.png/);
  // No footage plays under it, or in its place.
  expect([...container.querySelectorAll("video")].filter((v) => v.getAttribute("src") && v.style.opacity !== "0")).toEqual([]);
  expect(screen.getByText("Preparing preview…")).toBeTruthy();
});
