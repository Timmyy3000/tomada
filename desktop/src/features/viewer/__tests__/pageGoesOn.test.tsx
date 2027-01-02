import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { PreviewPin } from "../../../adapter/engine/previewAudio";
import { sequenceDuration } from "../../../domain/edits";
import { createEditorStore, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { Viewer } from "../Viewer";

/*
 * The sound goes over from the page's player to the engine while a scene plays: until the engine's is there, what was
 * heard is heard on. Measured in the installed app it was silent for 0.2 to 0.4 s, as the page let go of it at once.
 */
const RATE = 48000;
const audio = vi.hoisted(() => ({ ctx: { state: "running", currentTime: 0, sampleRate: 48000 } as Record<string, unknown> & { currentTime: number } }));
vi.mock("../mixer", async (orig) => ({ ...(await orig<object>()), scheduledRoute: () => ({ ctx: audio.ctx, sum: {}, monitor: { gain: { value: 1 } } }) }));

let frames: FrameRequestCallback[] = [];
const tick = () =>
  act(async () => {
    for (const f of frames.splice(0)) f(performance.now());
  });
beforeEach(() => {
  frames = [];
  Object.assign(audio.ctx, {
    currentTime: 0,
    getOutputTimestamp: () => ({ contextTime: audio.ctx.currentTime, performanceTime: performance.now() }),
    createBuffer: () => ({ copyToChannel: () => {} }),
    createBufferSource: () => ({ connect: () => {}, disconnect: () => {}, stop: () => {}, start: () => {} }),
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

it.each(["the button", "an edit"])("the page plays what it played until the engine is there, after %s", async (by) => {
  const client = new FixtureClient();
  const id = putSceneFilm(client);
  let there = () => {};
  const ready = new Promise<void>((r) => (there = r));
  const engine = {
    window: async (pin: PreviewPin, a: number, w: number) => {
      await ready;
      const end = Math.min(a + w, pin.total);
      return { first: a, end, left: new Float32Array(end - a), right: new Float32Array(end - a), exact: true, sha256: "", stateHash: "h", reused: 0, decoded: 1 };
    },
    prewarm: async () => ({}),
  };
  const store = createEditorStore(client);
  const now = () => store.getState();
  const sound = (of: string) => ({ engine, pin: { project: of, revision: 1, fps: { n: 30n, d: 1n }, rate: RATE, total: (sequenceDuration(now().project!.sequence) * RATE) / 30 } });
  Object.assign(client, { previewAudio: sound, previewFilm: sound });
  await now().openProject(id);
  await now().openScene(sceneIdOf(11));
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  const heard = () => [...document.querySelectorAll<HTMLElement>("audio[data-voice]:not([data-standby])")].map((e) => e.dataset.voice);
  act(() => now().seek(90));
  act(() => now().setPlaying(true));
  await tick();
  expect(heard()).toEqual(["s0"]);
  if (by === "the button") act(() => now().setHearFilm(true));
  else {
    const project = now().project!;
    act(() => store.setState({ project: { ...project, sequence: { ...project.sequence, clips: project.sequence.clips.map((c) => (c.id === "s0" ? { ...c, speed: 2 } : c)) } } }));
  }
  for (let i = 0; i < 5; i++) await tick();
  expect(heard()).toEqual(["s0"]);
  there();
  await vi.waitFor(async () => {
    audio.ctx.currentTime += 0.1;
    await tick();
    expect(heard()).toEqual([]);
  });
  expect(now().playing).toBe(true);
});
