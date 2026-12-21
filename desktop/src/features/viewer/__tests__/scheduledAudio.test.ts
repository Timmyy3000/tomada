import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createStore, type StoreApi } from "zustand";
import type { PreviewPin } from "../../../adapter/engine/previewAudio";
import type { Project, Track } from "../../../domain/types";
import type { EditorStore } from "../../../state/store";
import { heardTracks, useScheduledAudio } from "../useScheduledAudio";

// One running context at 48 kHz, replaced when a test says (an output change); no window ever comes, so it is never
// asked for a buffer. Each Scheduler made records the context it runs on.
const audio = vi.hoisted(() => {
  const route = () => ({ ctx: { state: "running", currentTime: 0, sampleRate: 48000 }, sum: {}, monitor: { gain: { value: 1 } } });
  return { route, now: route(), contexts: [] as unknown[] };
});
vi.mock("../mixer", () => ({ scheduledRoute: () => audio.now, setTrackMetersUnavailable: () => {} }));
vi.mock("../scheduler", async (orig) => {
  const real = await orig<typeof import("../scheduler")>();
  class Scheduler extends real.Scheduler {
    constructor(...args: ConstructorParameters<typeof real.Scheduler>) {
      super(...args);
      audio.contexts.push(args[0]);
    }
  }
  return { ...real, Scheduler };
});

const track = (id: string, over: Partial<Track> = {}): Track => ({ id, ref: id, role: id.startsWith("A") ? "audio" : "video", initialRole: "audio", hidden: false, muted: false, locked: false, soloed: false, color: null, ...over });
const project = (tracks: Track[]) => ({ id: "p", sequence: { tracks } }) as unknown as Project;

describe("the tracks scheduled preview sound hears", () => {
  it("asks for every track unless this app holds a solo or a hidden track; stored mutes are the engine's", () => {
    expect(heardTracks(project([track("V1"), track("A1"), track("A2")]))).toBeUndefined();
    expect(heardTracks(project([track("A1", { muted: true }), track("A2")]))).toBeUndefined();
    expect(heardTracks(project([track("A1"), track("A2", { soloed: true })]))).toEqual(["A2"]);
    expect(heardTracks(project([track("A1", { hidden: true }), track("A2")]))).toEqual(["A2"]);
    // A soloed track that is muted: nothing is heard, never everything.
    expect(heardTracks(project([track("A1"), track("A2", { soloed: true, muted: true })]))).toEqual([]);
  });
});

describe("scheduled preview sound that can't be had", () => {
  it("stops playback and says why when the engine fails a window", async () => {
    const pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 480000 };
    const engine = { window: () => Promise.reject(new Error("engine stopped")), prewarm: async () => ({}) };
    const notices: string[] = [];
    const api = createStore(() => ({
      playing: true,
      client: { previewAudio: () => ({ engine, pin }) },
      notify: (text: string) => notices.push(text),
      setPlaying: (playing: boolean) => api.setState({ playing }),
    })) as unknown as StoreApi<EditorStore>;
    const { result } = renderHook(() => useScheduledAudio(api, project([track("A1")]), true, false, () => Promise.resolve(), true, 0));
    await act(async () => {
      result.current.current!.seek(0);
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(notices).toEqual([expect.stringMatching(/^Playback stopped/)]);
    expect(api.getState().playing).toBe(false);
  });
});

describe("scheduled preview sound after an output change", () => {
  it("a play after the device changed while paused runs on the new context, not the closed one", () => {
    const pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 480000 };
    const engine = { window: () => new Promise<never>(() => {}), prewarm: async () => ({}) };
    const api = createStore(() => ({ playing: true, client: { previewAudio: () => ({ engine, pin }) }, notify: () => {}, setPlaying: () => {} })) as unknown as StoreApi<EditorStore>;
    const p = project([track("A1")]);
    audio.contexts.length = 0;
    const first = audio.now.ctx;
    const { result, rerender } = renderHook(({ active }) => useScheduledAudio(api, p, active, false, () => Promise.resolve(), true, 0), { initialProps: { active: true } });
    act(() => result.current.current!.seek(0));
    rerender({ active: false }); // paused
    audio.now = audio.route(); // the output changed: a new context
    rerender({ active: true });
    act(() => result.current.current!.seek(0));
    expect(audio.contexts).toEqual([first, audio.now.ctx]);
  });
});

describe("pictures wait for the scheduled sound", () => {
  it("the driver says nothing is heard while the first window hasn't come, so the Viewer holds its pictures", () => {
    const pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 480000 };
    const engine = { window: () => new Promise<never>(() => {}), prewarm: async () => ({}) };
    const api = createStore(() => ({ playing: true, client: { previewAudio: () => ({ engine, pin }) }, notify: () => {}, setPlaying: () => {} })) as unknown as StoreApi<EditorStore>;
    const { result } = renderHook(() => useScheduledAudio(api, project([track("A1")]), true, false, () => Promise.resolve(), true, 0));
    act(() => result.current.current!.seek(0));
    expect(result.current.current!.heard(performance.now())).toBe(false);
  });
});
