import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createStore, type StoreApi } from "zustand";
import type { PreviewPin } from "../../../adapter/engine/previewAudio";
import type { Project, Track } from "../../../domain/types";
import type { EditorStore } from "../../../state/store";
import { heardTracks, useBeside, useScheduledAudio } from "../useScheduledAudio";

// One running context at 48 kHz, replaced when a test says (an output change); no window ever comes, so it is never
// asked for a buffer. Each Scheduler made records the context it runs on.
const audio = vi.hoisted(() => {
  const route = () => ({ ctx: { state: "running", currentTime: 0, sampleRate: 48000 }, sum: {}, monitor: { gain: { value: 1 } } });
  return { route, now: route(), contexts: [] as unknown[], heard: null as number | null, page: [] as unknown[] };
});
vi.mock("../mixer", () => ({ scheduledRoute: () => audio.now, setTrackMetersUnavailable: () => {}, pageSilentFrom: (when: number) => audio.page.push(when), pageHeard: () => audio.page.push("heard") }));
vi.mock("../scheduler", async (orig) => {
  const real = await orig<typeof import("../scheduler")>();
  class Scheduler extends real.Scheduler {
    constructor(...args: ConstructorParameters<typeof real.Scheduler>) {
      super(...args);
      audio.contexts.push(args[0]);
    }
    override stop() {
      return super.stop() ?? audio.heard;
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

describe("where the playhead stays", () => {
  const stopped = (frame: number, heard: number, opened?: string) => {
    const pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 1_440_000 };
    const engine = { window: () => new Promise<never>(() => {}), prewarm: async () => ({}) };
    const film = { id: "p", sequence: { tracks: [track("A1")], clips: [{ id: "c", start: 0, duration: 900 }] } } as unknown as Project;
    const api = createStore(() => ({ playing: true, frame, project: film, client: { previewAudio: () => ({ engine, pin }) }, notify: () => {}, setPlaying: () => {} })) as unknown as StoreApi<EditorStore>;
    const { rerender } = renderHook(({ active, shown }) => useScheduledAudio(api, shown, active, false, () => Promise.resolve(), true, 0), { initialProps: { active: true, shown: film } });
    audio.heard = heard;
    const shown = opened === undefined ? film : { ...film, id: opened };
    api.setState({ playing: false, project: shown });
    rerender({ active: false, shown });
    audio.heard = null;
    return api.getState().frame;
  };

  it("paused: on the first sample not heard, which is a little before the picture", () => {
    expect(stopped(420, 418)).toBe(418);
  });

  it("another version or film opened while it played: at the place that one was opened at", () => {
    expect(stopped(30, 418, "p of another version")).toBe(30);
  });

  it("at the end of the film: there, so that Play starts it again from its top", () => {
    expect(stopped(900, 899)).toBe(900);
  });
});

describe("an edit during scheduled playback", () => {
  it("keeps the driver, so the clock and the pictures go on, and the next start has the newest revision", () => {
    let pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 480000, sound: () => "a" };
    const asked: number[] = [];
    const engine = { window: (p: PreviewPin) => (asked.push(p.revision), new Promise<never>(() => {})), prewarm: async () => ({}) };
    const api = createStore(() => ({ playing: true, client: { previewAudio: () => ({ engine, pin }) }, notify: () => {}, setPlaying: () => {} })) as unknown as StoreApi<EditorStore>;
    const primed = () => Promise.resolve();
    const { result, rerender } = renderHook(({ p }) => useScheduledAudio(api, p, true, false, primed, true, 0), { initialProps: { p: project([track("A1")]) } });
    const driver = result.current.current!;
    act(() => driver.seek(0));
    expect(asked).toEqual([1, 1]);
    // A caption's text: another revision with the same sound.
    pin = { ...pin, revision: 2 };
    rerender({ p: project([track("A1")]) });
    expect(result.current.current).toBe(driver);
    expect(asked).toEqual([1, 1]);
    // Another sound: asked for at once, by the same driver.
    pin = { ...pin, revision: 3, sound: () => "b" };
    rerender({ p: project([track("A1")]) });
    expect(result.current.current).toBe(driver);
    expect(asked).toEqual([1, 1, 3, 3]);
    pin = { ...pin, revision: 4 };
    act(() => driver.seek(60));
    expect(asked.slice(4)).toEqual([4, 4]);
  });
});

describe("the first \"Hear the film\" while it plays", () => {
  it("leaves the page playing until the engine's mix is there, and only when the page played before", () => {
    const { result, rerender } = renderHook(({ on, engine }) => useBeside(on, engine), { initialProps: { on: false, engine: false } });
    rerender({ on: true, engine: false });
    expect(result.current).toBeNull();
    rerender({ on: true, engine: true });
    const done = result.current!;
    rerender({ on: true, engine: true });
    expect(result.current).toBe(done);
    act(() => done());
    expect(result.current).toBeNull();
    // Played by the engine from the start: nothing stands beside it.
    rerender({ on: false, engine: true });
    rerender({ on: true, engine: true });
    expect(result.current).toBeNull();
  });

  it("the page falls silent just as the mix comes in, and the picture goes over to its clock after that", async () => {
    vi.useFakeTimers();
    try {
      audio.now = audio.route();
      audio.page.length = 0;
      const placed: number[] = [];
      Object.assign(audio.now.ctx, {
        createBuffer: () => ({ copyToChannel: () => {} }),
        createBufferSource: () => ({ connect: () => {}, disconnect: () => {}, stop: () => {}, start: (at: number) => placed.push(at) }),
      });
      const pin: PreviewPin = { project: "p.toma", revision: 1, fps: { n: 30n, d: 1n }, rate: 48000, total: 4_800_000 };
      const engine = { window: async (_p: unknown, a: number, w: number) => ({ first: a, end: a + w, left: new Float32Array(w), right: new Float32Array(w), exact: true, sha256: "", stateHash: "h", reused: 0, decoded: 1 }), prewarm: async () => ({}) };
      const api = createStore(() => ({ playing: true, frame: 90, project: null, client: { previewAudio: () => ({ engine, pin }) }, notify: () => {}, setPlaying: () => {} })) as unknown as StoreApi<EditorStore>;
      const done = vi.fn();
      const { result, unmount } = renderHook(() => useScheduledAudio(api, project([track("A1")]), true, false, () => Promise.resolve(), true, 0, null, done));
      audio.page.length = 0;
      // By the page's clock until then.
      expect(result.current.current).toBeNull();
      await act(async () => void (api.setState({ frame: 91 }), await vi.advanceTimersByTimeAsync(0)));
      expect([placed.length > 0, audio.page]).toEqual([true, [placed[0]]]);
      expect([result.current.current, done.mock.calls.length]).toEqual([null, 0]);
      await act(async () => void (await vi.advanceTimersByTimeAsync(100)));
      expect(done).toHaveBeenCalledOnce();
      expect(result.current.current).toMatchObject({ fresh: false });
      unmount();
      expect(audio.page.at(-1)).toBe("heard");
    } finally {
      vi.useRealTimers();
    }
  });
});
