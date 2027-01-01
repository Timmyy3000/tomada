import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { PreviewPin } from "../../../adapter/engine/previewAudio";
import { sequenceDuration } from "../../../domain/edits";
import { createEditorStore, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { Viewer } from "../Viewer";

/*
 * Into a scene and out of it while the sound of the engine plays: what ends is the film's playback, and where that
 * stopped is a time of the film. It must not become the playhead of the scene, nor the other way round.
 */
const RATE = 48000;
const audio = vi.hoisted(() => ({ ctx: { state: "running", currentTime: 0, sampleRate: 48000 } as Record<string, unknown> & { currentTime: number }, placed: 0 }));
vi.mock("../mixer", async (orig) => ({
  ...(await orig<object>()),
  scheduledRoute: () => ({ ctx: audio.ctx, sum: {}, monitor: { gain: { value: 1 } } }),
}));

let frames: FrameRequestCallback[] = [];
/** One animation frame of the playback clock. */
const tick = () =>
  act(async () => {
    for (const f of frames.splice(0)) f(performance.now());
  });
beforeEach(() => {
  frames = [];
  audio.placed = 0;
  Object.assign(audio.ctx, {
    currentTime: 0,
    getOutputTimestamp: () => ({ contextTime: audio.ctx.currentTime, performanceTime: performance.now() }),
    createBuffer: () => ({ copyToChannel: () => {} }),
    createBufferSource: () => ({ connect: () => {}, disconnect: () => {}, stop: () => {}, start: () => void audio.placed++ }),
  });
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((f) => frames.push(f));
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
});
afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

it.each([
  ["its own sound", false],
  ["the film", true],
])("into a scene while the film plays, and out of it while the scene plays %s: the playhead stays at its place", async (_name, hear) => {
  // The scene's own sound comes from the engine too.
  localStorage.setItem("tomada.scheduledAudio", "1");
  const client = new FixtureClient();
  const id = putSceneFilm(client);
  const engine = {
    window: async (pin: PreviewPin, a: number, w: number) => {
      const end = Math.min(a + w, pin.total);
      return { first: a, end, left: new Float32Array(end - a), right: new Float32Array(end - a), exact: true, sha256: "", stateHash: "h", reused: 0, decoded: 1 };
    },
    prewarm: async () => ({}),
  };
  const sound = (of: string) => ({ engine, pin: { project: of, revision: 1, fps: { n: 30n, d: 1n }, rate: RATE, total: (sequenceDuration(store.getState().project!.sequence) * RATE) / 30 } });
  Object.assign(client, { previewAudio: sound, previewFilm: sound });
  const store = createEditorStore(client);
  await store.getState().openProject(id);
  const now = () => store.getState();
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  /** Two seconds are heard. */
  const play = async () => {
    const [from, placed] = [now().frame, audio.placed];
    act(() => now().setPlaying(true));
    await tick();
    await vi.waitFor(() => expect(audio.placed).toBeGreaterThan(placed));
    audio.ctx.currentTime += 2;
    await tick();
    expect(now().frame - from).toBeGreaterThan(20);
  };

  const clip = now().project!.sequence.clips.find((c) => c.scene?.id === sceneIdOf(12))!;
  act(() => now().seek(clip.start + 60));
  await play();
  let at = now().frame;
  await act(async () => void (await now().openScene(sceneIdOf(12))));
  expect([now().playing, now().frame]).toEqual([false, at - clip.start + clip.sourceIn]);

  act(() => now().setHearFilm(hear));
  await play();
  at = now().frame;
  await act(async () => void (await now().openScene(null)));
  expect([now().playing, now().frame]).toEqual([false, at + clip.start - clip.sourceIn]);
});
