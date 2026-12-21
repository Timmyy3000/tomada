import { fireEvent, render } from "@testing-library/react";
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
    const line = container.querySelector(`[data-clip-id="${clipId}"] [data-gain="clip"]`)!;
    fireEvent.pointerDown(line, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerUp(line, { clientX: 100, clientY: 100, pointerId: 1 });
  };
  return { store, click };
}

describe("a click on the volume line selects like the clip body", () => {
  it("keeps a multi-selection the clip is in", async () => {
    const { store, click } = await setup();
    store.getState().selectClips(["c-interview-a", "c-music", "c-whoosh"]);
    click("c-interview-a");
    expect([...store.getState().selectedClipIds].sort()).toEqual(["c-interview-a", "c-music", "c-whoosh"]);
  });

  it("selects a clip outside the selection on its own", async () => {
    const { store, click } = await setup();
    store.getState().selectClips(["c-interview-a", "c-whoosh"]);
    click("c-music");
    expect(store.getState().selectedClipIds).toEqual(["c-music"]);
  });
});
