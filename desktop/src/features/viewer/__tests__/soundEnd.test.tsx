import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { applyEdit } from "../../../domain/edits";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";

/*
 * A tick at a cut: the element played on into the word that was cut out until the page drew the cut. Its end is set
 * ahead on the sound's clock, but not at a split, where the next piece carries on in the same element.
 */
const levels = vi.hoisted(() => [] as { voice: string | undefined; endsIn: number | undefined }[]);
vi.mock("../mixer", async (orig) => ({
  ...(await orig<object>()),
  setLevel: (el: HTMLMediaElement, _gain: number, _track?: string, endsIn?: number) => void levels.push({ voice: el.dataset.voice, endsIn }),
}));

beforeEach(() => {
  levels.length = 0;
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
});
afterEach(() => void vi.restoreAllMocks());

it.each([
  ["a cut", 30],
  ["a split", 0],
])("%s: the sound's end is set ahead only where something was cut out", async (_name, out) => {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const project = store.getState().project!;
  const a = project.sequence.clips.find((c) => c.id === "c-interview-a")!;
  const fps = project.sequence.fps;
  const at = a.start + 60;
  const split = applyEdit(project.sequence, { type: "split", clipIds: ["c-interview", "c-interview-a"], at }, () => 1e6);
  const clips = split.clips.map((c) => (c.start === at && c.assetId === a.assetId ? { ...c, sourceIn: c.sourceIn + out } : c));
  let time = 0;
  vi.spyOn(HTMLMediaElement.prototype, "currentTime", "get").mockImplementation(() => time);
  vi.spyOn(HTMLMediaElement.prototype, "currentTime", "set").mockImplementation(() => {});
  store.setState({ project: { ...project, sequence: { ...split, clips } }, frame: at - 30 });
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  const last = () => levels.filter((l) => l.voice === a.id).at(-1);
  act(() => store.setState({ playing: true }));
  time = (a.sourceIn + 30) / fps;
  act(() => store.setState({ frame: at - 29 }));
  expect(last()).toEqual({ voice: a.id, endsIn: undefined }); // a second away: nothing is set yet
  time = (a.sourceIn + 57) / fps;
  act(() => store.setState({ frame: at - 3 }));
  if (out) expect(last()!.endsIn).toBeCloseTo(3 / fps - 0.02);
  else expect(last()).toEqual({ voice: a.id, endsIn: undefined });
});
