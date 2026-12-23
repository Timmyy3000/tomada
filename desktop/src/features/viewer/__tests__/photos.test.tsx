import { act, fireEvent, render } from "@testing-library/react";
import { expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Clip, MediaAsset, Project } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";

/** Two photos in a row on V1 and a logo over both on V2, drawn by the page itself. */
async function photos() {
  const base = demoProject();
  const model = base.sequence.clips.find((c) => c.trackId === "t-v1")!;
  const media = ["one", "two", "logo"].map((id): MediaAsset => ({ ...base.media.find((m) => m.kind === "video")!, id, name: `${id}.png`, kind: "image", hasAudio: false, url: `${id}.png`, width: 1920, height: 1080, ...(id === "logo" ? { clear: true } : {}) }));
  const clip = (id: string, trackId: string, start: number, duration: number): Clip => {
    const { linkId: _none, ...rest } = model;
    return { ...rest, id, assetId: id, trackId, start, duration, sourceIn: 0, still: true } as Clip;
  };
  const project: Project = { ...base, media, sequence: { ...base.sequence, clips: [clip("one", "t-v1", 0, 60), clip("two", "t-v1", 60, 60), clip("logo", "t-v2", 0, 120)] } };
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  act(() => store.setState({ project, frame: 50 }));
  const { container } = render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  const img = (id: string) => container.querySelector<HTMLImageElement>(`img[src="${id}.png"]`);
  return { store, img, seen: () => ["one", "two", "logo"].filter((id) => img(id) && img(id)!.style.opacity !== "0") };
}

it("keeps the last photo under the next until that has loaded, also with a logo over them that is there already", async () => {
  const { store, img, seen } = await photos();
  fireEvent.load(img("one")!);
  fireEvent.load(img("logo")!);
  act(() => store.setState({ playing: true, frame: 59 }));
  expect(seen()).toEqual(["one", "logo"]);
  act(() => store.setState({ frame: 60 }));
  expect(seen()).toEqual(["one", "two", "logo"]);
  expect(Number(img("one")!.style.zIndex)).toBeLessThan(Number(img("two")!.style.zIndex));
  fireEvent.load(img("two")!);
  expect(seen()).toEqual(["two", "logo"]);
});

it("waits for no photo that can't come", async () => {
  const { store, img, seen } = await photos();
  fireEvent.load(img("one")!);
  fireEvent.load(img("logo")!);
  act(() => store.setState({ playing: true, frame: 60 }));
  fireEvent.error(img("two")!);
  expect(seen()).toEqual(["two", "logo"]);
});
