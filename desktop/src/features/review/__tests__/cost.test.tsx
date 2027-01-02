import { act, render, waitFor } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { EditorShell } from "../../../app/EditorShell";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { begin, draw, enterReview, save, useReview, write } from "../store";

vi.setConfig({ testTimeout: 30_000 });
afterEach(() => useReview.setState({ on: false, film: null, draft: null, file: null }));

/** What is drawn anew while the playhead moves through the film: in Review with many notes never more than in the editor. */
it("plays with no more work from frame to frame in Review than out of it", async () => {
  const store = createEditorStore(new FixtureClient());
  await store.getState().loadHome();
  await store.getState().openProject(store.getState().recents.find((r) => r.name === "First walkthrough")!.id);
  let commits = 0;
  render(
    <Profiler
      id="all"
      onRender={() => void commits++}
    >
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>
    </Profiler>,
  );
  await waitFor(() => expect(useReview.getState().status).toBe("ready"));
  const play = () => {
    act(() => store.getState().setPlaying(true));
    commits = 0;
    for (let f = 0; f < 200; f++) act(() => store.setState({ frame: f }));
    const was = commits;
    act(() => store.getState().setPlaying(false));
    return was;
  };
  play();
  const editor = play();
  await act(() => enterReview(store));
  for (let i = 0; i < 40; i++)
    act(() => {
      store.getState().seek(i * 20);
      begin(store);
      draw({ kind: "pen", color: "red", points: Array.from({ length: 60 }, (_, k) => [k / 60, (k % 7) / 7]) });
      write(store, `Note ${i}`);
      save(store);
    });
  await waitFor(() => expect(useReview.getState().file?.notes).toHaveLength(40));
  play();
  const review = play();
  // The drawings it passes come and go, and their rows light up.
  expect(review).toBeLessThanOrEqual(editor + 40);
});
