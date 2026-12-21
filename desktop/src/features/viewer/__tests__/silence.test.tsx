import { LOOKAHEAD_SETTLE_MS, seekTime } from "../playback";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext, type EditorStore } from "../../../state/store";
import type { StoreApi } from "zustand";
import { Viewer } from "../Viewer";

const FPS = 30;

/**
 * Fake media elements: jsdom has no playback, so track what a real element
 * would do. `play()` starts the element (or, with `deferPlay`, starts it only
 * when the test resolves the promise, like a slow decoder); `pause()` stops it.
 * `load()` is only recorded, so tests prove the viewer paused on its own.
 */
function fakeMedia() {
  const paused = new WeakMap<HTMLMediaElement, boolean>();
  const pending: (() => void)[] = [];
  const log: { el: HTMLMediaElement; op: "play" | "pause" | "load" }[] = [];
  const opts = { deferPlay: false };
  vi.spyOn(HTMLMediaElement.prototype, "paused", "get").mockImplementation(function (this: HTMLMediaElement) {
    return paused.get(this) ?? true;
  });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
    log.push({ el: this, op: "play" });
    if (!opts.deferPlay) {
      paused.set(this, false);
      return Promise.resolve();
    }
    return new Promise<void>((resolve) =>
      pending.push(() => {
        paused.set(this, false);
        resolve();
      }),
    );
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    log.push({ el: this, op: "pause" });
    paused.set(this, true);
  });
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(function (this: HTMLMediaElement) {
    log.push({ el: this, op: "load" });
  });
  return {
    opts,
    count: (el: HTMLMediaElement, op: "play" | "pause" | "load") => log.filter((l) => l.el === el && l.op === op).length,
    /** Start every deferred play() now, as a late decoder would, then let the resolve handlers run. */
    async resolvePending() {
      await act(async () => {
        for (const start of pending.splice(0)) start();
        await Promise.resolve();
      });
    },
  };
}

/** Nothing can be heard from the element: it is paused or muted. */
const silent = (el: HTMLMediaElement) => el.paused || el.muted;

let media: ReturnType<typeof fakeMedia>;
beforeEach(() => {
  // The playback clock is driven by hand: frames move only when the test sets them.
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  media = fakeMedia();
});
afterEach(() => vi.restoreAllMocks());

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  // These tests follow one sound at a time: mute the demo's music bed on A2, which would
  // otherwise take over the sound element whenever A1 has nothing to play.
  await store.getState().edit({ type: "track", trackId: "t-a2", patch: { muted: true } }, "mute");
  const view = render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  const video = document.querySelector("video")!;
  const audio = document.querySelector("audio")!;
  return { store, video, audio, unmount: view.unmount };
}

const muteTrack = (store: StoreApi<EditorStore>, trackId: string, muted: boolean) =>
  act(async () => {
    await store.getState().edit({ type: "track", trackId, patch: { muted } }, "mute");
  });

/** 0:13 is product.mp4 (silent) on V2 over the interview, whose linked sound on A1 plays through the audio element. */
async function playingOverProduct() {
  const env = await setup();
  act(() => env.store.setState({ frame: 13 * FPS }));
  act(() => env.store.getState().setPlaying(true));
  expect(env.audio.getAttribute("src")).toContain("interview");
  expect(env.audio.paused).toBe(false);
  // The product is a 38 % inset over the interview: both show, each in its own element. The inset is on top.
  const video = [...document.querySelectorAll("video")].find((v) => v.getAttribute("src")?.includes("product"))!;
  expect(video).toBeDefined();
  expect(video.muted).toBe(true);
  return { ...env, video };
}

describe("viewer silence", () => {
  it("muting A1 while playing pauses and unloads the sound element", async () => {
    const { store, audio, video } = await playingOverProduct();
    await muteTrack(store, "t-a1", true);
    expect(audio.paused).toBe(true);
    expect(audio.hasAttribute("src")).toBe(false);
    expect(media.count(audio, "load")).toBeGreaterThan(0);
    expect(audio.muted).toBe(true);
    // The silent picture keeps playing; nothing is audible.
    expect(video.paused).toBe(false);
    expect([audio, video].every(silent)).toBe(true);

    // Pausing afterwards leaves everything stopped, and preview unmute cannot bring the sound back.
    act(() => store.getState().setPlaying(false));
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    expect([audio, video].every(silent)).toBe(true);
  });

  it("unmuting A1 again reloads the sound at the playhead and plays it", async () => {
    const { store, audio } = await playingOverProduct();
    await muteTrack(store, "t-a1", true);
    const plays = media.count(audio, "play");
    await muteTrack(store, "t-a1", false);
    expect(audio.getAttribute("src")).toContain("interview");
    expect(audio.muted).toBe(false);
    expect(media.count(audio, "play")).toBe(plays + 1);
    // 0:13 on the timeline is 17 s into the interview (it starts at 0:06 with 10 s in).
    expect(audio.currentTime).toBeCloseTo(17);
  });

  it("playing past the end of the overlay at 0:20 keeps the dialogue on its own element: a picture cut moves no sound", async () => {
    const { store, audio, video } = await setup();
    act(() => store.setState({ frame: 19 * FPS }));
    act(() => store.getState().setPlaying(true));
    expect(audio.getAttribute("src")).toContain("interview");
    expect(audio.paused).toBe(false);
    const loads = media.count(audio, "load");
    act(() => store.setState({ frame: 20 * FPS + 5 }));
    // The interview is the top picture again, still muted: its dialogue plays on where it was, never handed over.
    expect(video.getAttribute("src")).toContain("interview");
    expect(video.muted).toBe(true);
    expect(video.paused).toBe(false);
    expect(audio.getAttribute("src")).toContain("interview");
    expect(audio.paused).toBe(false);
    expect(audio.muted).toBe(false);
    expect(media.count(audio, "load")).toBe(loads);
    expect(document.querySelectorAll("audio:not([data-standby])[src]")).toHaveLength(1);

    act(() => store.getState().setPlaying(false));
    expect(video.paused).toBe(true);
    expect([audio, video].every(silent)).toBe(true);
  });

  it("loads the dialogue starting at the 0:06 cut in standby, then plays that element without a reload or seek", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    const standby = document.querySelector<HTMLAudioElement>("audio[data-standby]")!;
    expect(standby.getAttribute("src")).toContain("interview");
    expect(standby.currentTime).toBe(seekTime(10)); // the clip's first frame, 10 s into the file
    expect(standby.paused).toBe(true);
    expect(standby.muted).toBe(true);
    const loads = media.count(standby, "load");
    const seeks = vi.fn();
    const proto = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime")!;
    Object.defineProperty(standby, "currentTime", { configurable: true, get: () => proto.get!.call(standby), set: seeks });
    // Every playback tick before the cut asks nothing more of it: a repeated seek restarts, and never lands.
    for (let f = 5 * FPS + 1; f < 6 * FPS; f++) act(() => store.setState({ frame: f }));
    expect(seeks).not.toHaveBeenCalled();
    act(() => store.setState({ frame: 6 * FPS + 1 }));
    expect(standby.hasAttribute("data-standby")).toBe(false);
    expect(standby.paused).toBe(false);
    expect(standby.muted).toBe(false);
    expect(media.count(standby, "load")).toBe(loads);
    expect(seeks).not.toHaveBeenCalled();
  });

  it("loads the next cut where a paused playhead settles, so Play just before it starts both on time (cold start, L16-L22)", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const { store } = await setup();
      const seeks = vi.fn();
      const standbys = () => [...document.querySelectorAll<HTMLMediaElement>("[data-standby]")].filter((e) => e.src.includes("interview"));
      act(() => store.setState({ frame: 5 * FPS }));
      act(() => void vi.advanceTimersByTime(LOOKAHEAD_SETTLE_MS - 1));
      expect(standbys()).toHaveLength(0); // still moving, for all it knows
      act(() => void vi.advanceTimersByTime(1));
      const warmed = standbys();
      expect(warmed.map((e) => e.tagName).sort()).toEqual(["AUDIO", "VIDEO"]);
      const proto = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime")!;
      for (const e of warmed) {
        expect(e.currentTime).toBe(seekTime(10));
        expect(e.paused && e.muted).toBe(true);
        Object.defineProperty(e, "currentTime", { configurable: true, get: () => proto.get!.call(e), set: seeks });
      }
      // A step while paused keeps them; so does Play. Neither restarts the seek.
      act(() => store.setState({ frame: 5 * FPS + 1 }));
      act(() => void vi.advanceTimersByTime(LOOKAHEAD_SETTLE_MS));
      act(() => store.getState().setPlaying(true));
      expect(standbys()).toEqual(warmed);
      act(() => store.setState({ frame: 6 * FPS }));
      expect(warmed.map((e) => [e.hasAttribute("data-standby"), e.paused])).toEqual([[false, false], [false, false]]);
      expect(seeks).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("hears a sound once, on the element that loaded it, when a paused playhead moves into it before settling again", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const { store } = await setup();
      const sounds = () => [...document.querySelectorAll("audio")].filter((a) => a.src.includes("interview"));
      act(() => store.setState({ frame: 5 * FPS }));
      act(() => void vi.advanceTimersByTime(LOOKAHEAD_SETTLE_MS));
      const [warmed] = sounds();
      expect(warmed!.hasAttribute("data-standby")).toBe(true);
      // Still looking ahead from 5 s, where this sound is upcoming: it is heard now, so it is no standby.
      act(() => store.setState({ frame: 6 * FPS }));
      expect(sounds()).toEqual([warmed]);
      expect(warmed!.hasAttribute("data-standby")).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("says a standby can't play only once it is heard, not up to 2 s early", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    const standby = document.querySelector<HTMLAudioElement>("audio[data-standby]")!;
    Object.defineProperty(standby, "error", { configurable: true, value: { code: 2 } }); // network: the file went away
    fireEvent.error(standby);
    expect(screen.queryByRole("status")).toBeNull();
    act(() => store.setState({ frame: 6 * FPS + 1 }));
    expect(screen.getByRole("status")).toHaveTextContent(/media isn't generated/); // the demo's wording for a missing file
  });

  it("keeps a heard sound on its picture's clock by nudging its rate, never by seeking it (L15)", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 7 * FPS }));
    act(() => store.getState().setPlaying(true));
    const picture = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
    const sound = [...document.querySelectorAll("audio")].find((a) => a.src.includes("interview") && !a.dataset.standby)!;
    let shown = 11.2; // the picture 170 ms ahead of its sound, as aC2 started late in L15
    let heard = 11.0 + 1 / FPS;
    let seeks = 0;
    Object.defineProperty(picture, "currentTime", { configurable: true, get: () => shown });
    Object.defineProperty(picture, "readyState", { configurable: true, value: 4 });
    Object.defineProperty(sound, "currentTime", { configurable: true, get: () => heard, set: () => void seeks++ });
    Object.defineProperty(sound, "paused", { configurable: true, get: () => false });
    for (let f = 1; f <= 30; f++) {
      shown += 1 / FPS;
      heard += sound.playbackRate / FPS;
      act(() => store.setState({ frame: 7 * FPS + f }));
    }
    expect(seeks).toBe(0);
    // Caught up at up to 10% fast; back to normal speed once within 1.5 frames.
    for (let f = 31; f <= 150 && sound.playbackRate !== 1; f++) {
      expect(sound.playbackRate).toBeGreaterThan(1);
      expect(sound.playbackRate).toBeLessThanOrEqual(1.1);
      shown += 1 / FPS;
      heard += sound.playbackRate / FPS;
      act(() => store.setState({ frame: 7 * FPS + f }));
    }
    expect(sound.playbackRate).toBe(1);
    expect(Math.abs(shown - heard)).toBeLessThanOrEqual(1.5 / FPS);
    expect(seeks).toBe(0);
  });

  it("plays at normal speed again once its lip-sync picture is gone (an L-cut moved on mid-nudge)", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 7 * FPS }));
    act(() => store.getState().setPlaying(true));
    const picture = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
    const sound = [...document.querySelectorAll("audio")].find((a) => a.src.includes("interview") && !a.dataset.standby)!;
    Object.defineProperty(picture, "currentTime", { configurable: true, get: () => 11.3 });
    Object.defineProperty(picture, "readyState", { configurable: true, value: 4 });
    Object.defineProperty(sound, "currentTime", { configurable: true, get: () => 11.1, set: () => {} });
    Object.defineProperty(sound, "paused", { configurable: true, get: () => false });
    act(() => store.setState({ frame: 7 * FPS + 1 }));
    expect(sound.playbackRate).toBeGreaterThan(1);
    picture.setAttribute("data-layer", "elsewhere"); // the picture cut to another file
    act(() => store.setState({ frame: 7 * FPS + 2 }));
    expect(sound.playbackRate).toBe(1);
  });

  it("seeks a sound landing from its own seek once, then nudges: a lip seek that lands late never earns another", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 7 * FPS }));
    act(() => store.getState().setPlaying(true));
    let ms = 1000;
    vi.spyOn(performance, "now").mockImplementation(() => ms);
    const picture = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
    const sound = [...document.querySelectorAll("audio")].find((a) => a.src.includes("interview") && !a.dataset.standby)!;
    let shown = 11;
    let heard = 10.5;
    let seeking = true; // landing from a seek of its own (a cut)
    let seeks = 0;
    Object.defineProperty(picture, "currentTime", { configurable: true, get: () => shown });
    Object.defineProperty(picture, "readyState", { configurable: true, value: 4 });
    Object.defineProperty(sound, "seeking", { configurable: true, get: () => seeking });
    Object.defineProperty(sound, "paused", { configurable: true, get: () => false });
    // Every seek is in flight for the next frame, then lands 100 ms behind where it was asked to go.
    let inFlight = 0;
    Object.defineProperty(sound, "currentTime", { configurable: true, get: () => heard, set: (v: number) => void ((heard = v - 0.1), (seeking = true), (inFlight = 1), seeks++) });
    act(() => store.setState({ frame: 7 * FPS + 1 }));
    seeking = false;
    for (let f = 2; f <= 13; f++) {
      ms += 1000; // past the cooldown every frame: only the landing rule stops a re-seek
      shown += 1 / FPS;
      heard += sound.playbackRate / FPS;
      if (inFlight > 0) inFlight--;
      else seeking = false;
      act(() => store.setState({ frame: 7 * FPS + f }));
    }
    expect(seeks).toBe(1);
    expect(sound.playbackRate).toBeGreaterThan(1);
  });

  it("starts a standby sound on its first frame, not a frame later (trace)", async () => {
    const g = globalThis as { __tomadaTrace?: { kind: string; el?: string }[] };
    g.__tomadaTrace = [];
    try {
      const { store } = await setup();
      act(() => store.setState({ frame: 5 * FPS }));
      act(() => store.getState().setPlaying(true));
      for (let f = 5 * FPS + 1; f < 6 * FPS; f++) act(() => store.setState({ frame: f }));
      const before = g.__tomadaTrace.filter((e) => e.kind === "play" && e.el === "c-interview-a").length;
      act(() => store.setState({ frame: 6 * FPS }));
      expect(g.__tomadaTrace.filter((e) => e.kind === "play" && e.el === "c-interview-a").length).toBe(before + 1);
      expect(g.__tomadaTrace.some((e) => e.kind === "seek" && e.el === "c-interview-a")).toBe(false);
    } finally {
      delete g.__tomadaTrace;
    }
  });

  it("aligns a same-file pair on the first frame after both seeks land at a cut (played from 0.5 s before)", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 5.5 * FPS }));
    act(() => store.getState().setPlaying(true));
    let ms = 1000;
    vi.spyOn(performance, "now").mockImplementation(() => ms);
    act(() => store.setState({ frame: 6 * FPS })); // the cut: both start seeking
    const picture = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
    const sound = [...document.querySelectorAll("audio")].find((a) => a.src.includes("interview") && !a.dataset.standby)!;
    let seeking = true;
    let shown = 10;
    let heard = 10.2; // mid-seek, the two read different times: not a reason to seek
    let lipSeeks = 0;
    Object.defineProperty(picture, "currentTime", { configurable: true, get: () => shown, set: (v: number) => void (shown = v) });
    Object.defineProperty(picture, "readyState", { configurable: true, value: 4 });
    for (const el of [picture, sound]) Object.defineProperty(el, "seeking", { configurable: true, get: () => seeking });
    Object.defineProperty(sound, "currentTime", { configurable: true, get: () => heard, set: (v: number) => void ((heard = v), lipSeeks++) });
    for (let f = 1; f <= 15; f++) {
      ms += 1000 / FPS;
      act(() => store.setState({ frame: 6 * FPS + f })); // 0.5 s seeking: nothing is chased
    }
    expect(lipSeeks).toBe(0);
    // Both land, the sound 300 ms behind its picture (Windows, L13 at 28.3 s).
    seeking = false;
    shown = 10.38;
    heard = 10.08;
    ms += 1000 / FPS;
    act(() => store.setState({ frame: 6 * FPS + 16 }));
    expect(lipSeeks).toBe(1);
    expect(Math.abs(shown - heard)).toBeLessThanOrEqual(0.045);
  });

  it("plays a 1-frame sound a slow frame stepped over (29 -> 31), late but whole, and not after a seek", async () => {
    const { store } = await setup();
    act(() =>
      store.setState((s) => ({
        project: {
          ...s.project!,
          sequence: {
            ...s.project!.sequence,
            clips: [
              ...s.project!.sequence.clips,
              {
                id: "c-pop",
                trackId: "t-a1",
                assetId: "m-music",
                start: 30,
                sourceIn: 90,
                duration: 1,
              },
            ],
          },
        },
      })),
    );
    const pop = () =>
      [...document.querySelectorAll("audio")].find(
        (a) => a.src.includes("music") && !a.dataset.standby,
      );
    act(() => store.setState({ frame: 29 }));
    act(() => store.getState().setPlaying(true));
    act(() => store.setState({ frame: 31 }));
    expect(pop()).toBeDefined();
    expect(silent(pop()!)).toBe(false);
    act(() => store.setState({ frame: 32 })); // its one frame has played
    expect(pop()).toBeUndefined();
    act(() => store.setState({ frame: 29 }));
    act(() => store.setState({ frame: 29 + 20 })); // a seek past it, not a slow frame
    expect(pop()).toBeUndefined();
  });

  it("loads a standby for a second sound carrying on from the same one, not for the first", async () => {
    const { store } = await setup();
    const at = (n: number) => n * FPS;
    const split = (extra: boolean) =>
      act(() =>
        store.setState((s) => {
          const seq = s.project!.sequence;
          const rest = { trackId: "t-a1", assetId: "m-interview", sourceIn: at(14), start: at(10), duration: at(14) };
          const clips = seq.clips.filter((c) => c.id !== "c-interview-a" && c.id !== "c-music");
          clips.push({ ...rest, id: "c-a", sourceIn: at(10), start: at(6), duration: at(4) }, { ...rest, id: "c-b" });
          if (extra) clips.push({ ...rest, id: "c-c", trackId: "t-a2" });
          return { project: { ...s.project!, sequence: { ...seq, clips, tracks: seq.tracks.map((t) => ({ ...t, muted: false })) } } };
        }),
      );
    const standbys = () => [...document.querySelectorAll<HTMLAudioElement>("audio[data-standby]")].filter((a) => a.src.includes("interview")).length;
    split(false);
    act(() => store.setState({ frame: at(9) }));
    act(() => store.getState().setPlaying(true));
    expect(standbys()).toBe(0); // one heir: it takes the heard sound's element at the joint
    act(() => store.getState().setPlaying(false));
    split(true);
    act(() => store.getState().setPlaying(true));
    expect(standbys()).toBe(1); // two heirs: the second loads ahead
  });

  it("traces seeks and plays only once tracing is on, naming each element by its clip", async () => {
    const g = globalThis as { __tomadaTrace?: { kind: string; el?: string }[] };
    const { store } = await setup();
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    expect(g.__tomadaTrace).toBeUndefined(); // off: nothing kept
    act(() => store.getState().setPlaying(false));
    g.__tomadaTrace = [];
    try {
      act(() => store.setState({ frame: FPS })); // the next sound is out of reach here: its standby lets it go
      act(() => store.getState().setPlaying(true));
      act(() => store.setState({ frame: 5 * FPS }));
      await act(async () => {});
      const seen = g.__tomadaTrace.map((e) => `${e.kind} ${e.el}`);
      expect(seen).toContain("play c-street");
      expect(seen).toContain("playing c-street");
      expect(seen).toContain("seek c-interview-a (standby)"); // the next sound, loaded ahead
    } finally {
      delete g.__tomadaTrace;
    }
  });

  it("holds the last presented picture under a cut until the new one presents, never black", async () => {
    const g = globalThis as { __tomadaTrace?: { kind: string; clip?: string }[] };
    const { store } = await setup();
    const ready = (el: HTMLVideoElement, event: string) => {
      Object.defineProperty(el, "readyState", { configurable: true, value: 4 });
      fireEvent(el, new Event(event));
    };
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    const street = document.querySelector<HTMLVideoElement>('video[data-layer="c-street"]')!;
    act(() => ready(street, "playing"));
    g.__tomadaTrace = [];
    try {
      act(() => store.setState({ frame: 6 * FPS })); // the cut: the interview hasn't a frame yet
      expect(street.dataset.held).toBe("true");
      expect(street.getAttribute("src")).toContain("street");
      expect(street.style.zIndex).toBe("-1");
      expect(street.paused).toBe(true);
      expect(g.__tomadaTrace.filter((e) => e.kind === "deadlineMiss").map((e) => e.clip)).toEqual(["c-interview"]);
      act(() => store.setState({ frame: 6 * FPS + 1 }));
      expect(g.__tomadaTrace.filter((e) => e.kind === "deadlineMiss")).toHaveLength(1); // once per late cut
      const interview = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
      act(() => ready(interview, "seeked"));
      expect(street.dataset.held).toBeUndefined();
      expect(street.getAttribute("src")).toBeNull(); // let go, unloaded
    } finally {
      delete g.__tomadaTrace;
    }
  });

  it("holds nothing at a cut whose standby already has its frame", async () => {
    const { store } = await setup();
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    const street = document.querySelector<HTMLVideoElement>('video[data-layer="c-street"]')!;
    const interview = document.querySelector<HTMLVideoElement>('video[data-layer="c-interview"]')!;
    for (const el of [street, interview]) Object.defineProperty(el, "readyState", { configurable: true, value: 4 });
    act(() => void fireEvent(street, new Event("playing")));
    const g = globalThis as { __tomadaTrace?: { kind: string }[] };
    g.__tomadaTrace = [];
    try {
      act(() => store.setState({ frame: 6 * FPS }));
      expect(document.querySelector("video[data-held]")).toBeNull();
      expect(street.getAttribute("src")).toBeNull();
      expect(g.__tomadaTrace.filter((e) => e.kind === "deadlineMiss")).toEqual([]); // on time: no miss
    } finally {
      delete g.__tomadaTrace;
    }
  });

  it("plays a caught sound at its level as it plays: a fade-in comes up (29 -> 40)", async () => {
    const { store } = await setup();
    act(() =>
      store.setState((s) => ({
        project: {
          ...s.project!,
          sequence: {
            ...s.project!.sequence,
            clips: [...s.project!.sequence.clips, { id: "c-swell", trackId: "t-a1", assetId: "m-music", start: 30, sourceIn: 90, duration: 10, sound: { fadeIn: 8, fadeOut: 0 } }],
          },
        },
      })),
    );
    const swell = () => [...document.querySelectorAll("audio")].find((a) => a.src.includes("music") && !a.dataset.standby);
    act(() => store.setState({ frame: 29 }));
    act(() => store.getState().setPlaying(true));
    act(() => store.setState({ frame: 40 }));
    expect(swell()!.volume).toBeLessThan(0.1); // its first sample: the fade starts from silence
    act(() => store.setState({ frame: 46 }));
    expect(swell()!.volume).toBeGreaterThan(0.5); // six frames in, most of the way up
  });

  it("hands a razor joint's element on, never holding the clip it continues", async () => {
    const { store } = await setup();
    const at = (n: number) => n * FPS;
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        const rest = seq.clips.filter((c) => c.id !== "c-interview");
        const x = { id: "c-x", trackId: "t-v1", assetId: "m-interview", start: at(6), sourceIn: at(10), duration: at(4) };
        return { project: { ...s.project!, sequence: { ...seq, clips: [...rest, x, { ...x, id: "c-y", start: at(10), sourceIn: at(14), duration: at(14) }] } } };
      }),
    );
    act(() => store.setState({ frame: at(9) }));
    act(() => store.getState().setPlaying(true));
    const x = document.querySelector<HTMLVideoElement>('video[data-layer="c-x"]')!;
    Object.defineProperty(x, "readyState", { configurable: true, value: 4 });
    act(() => void fireEvent(x, new Event("playing")));
    act(() => store.setState({ frame: at(10) }));
    expect(x.dataset.layer).toBe("c-y"); // the same element carries on
    expect(document.querySelector("video[data-held]")).toBeNull();
  });

  it("holds nothing after a gap: the picture after it comes in over black", async () => {
    const { store } = await setup();
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        return { project: { ...s.project!, sequence: { ...seq, clips: seq.clips.map((c) => (c.id === "c-interview" ? { ...c, start: 7 * FPS } : c)) } } };
      }),
    );
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    const street = document.querySelector<HTMLVideoElement>('video[data-layer="c-street"]')!;
    Object.defineProperty(street, "readyState", { configurable: true, value: 4 });
    act(() => void fireEvent(street, new Event("playing")));
    act(() => store.setState({ frame: 6 * FPS + 15 })); // the gap
    act(() => store.setState({ frame: 7 * FPS })); // the interview, not ready
    expect(document.querySelector("video[data-held]")).toBeNull();
  });

  it("never loads a missing file ahead", async () => {
    const { store } = await setup();
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-interview" ? { ...m, status: "missing" as const } : m)) } });
    });
    act(() => store.setState({ frame: 5 * FPS }));
    act(() => store.getState().setPlaying(true));
    expect(document.querySelector("audio[data-standby]")).toBeNull();
  });

  it("a gap stops and unloads the picture", async () => {
    const { store, video } = await setup();
    act(() =>
      store.setState((s) => ({
        project: {
          ...s.project!,
          sequence: {
            ...s.project!.sequence,
            clips: [
              { id: "c-a", trackId: "t-v1", assetId: "m-interview", start: 0, sourceIn: 0, duration: 4 * FPS },
              { id: "c-b", trackId: "t-v1", assetId: "m-beach", start: 8 * FPS, sourceIn: 0, duration: 4 * FPS },
            ],
          },
        },
        frame: 2 * FPS,
      })),
    );
    act(() => store.getState().setPlaying(true));
    expect(video.paused).toBe(false);
    act(() => store.setState({ frame: 5 * FPS }));
    expect(video.paused).toBe(true);
    expect(video.hasAttribute("src")).toBe(false);
    expect(video.muted).toBe(true);
    expect(media.count(video, "load")).toBeGreaterThan(0);
    // Playing on into the next clip starts it from its own start.
    act(() => store.setState({ frame: 8 * FPS }));
    expect(video.getAttribute("src")).toContain("beach");
    expect(video.paused).toBe(false);
  });

  it("a play() that resolves after a pause does not restart playback", async () => {
    media.opts.deferPlay = true;
    const { store, video, audio } = await setup();
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    act(() => store.getState().setPlaying(false));
    await media.resolvePending();
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
  });

  it("a play() that resolves after the sound clip went away does not restart it", async () => {
    media.opts.deferPlay = true;
    const { store, audio } = await setup();
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    await muteTrack(store, "t-a1", true);
    await media.resolvePending();
    expect(audio.paused).toBe(true);
  });

  it("a play() still pending at unmount does not start", async () => {
    media.opts.deferPlay = true;
    const { store, video, audio, unmount } = await setup();
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    unmount();
    await media.resolvePending();
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
  });

  it("unmounting while playing pauses both elements", async () => {
    const { video, audio, unmount } = await playingOverProduct();
    unmount();
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
  });

  it("going back from a playing source file to the timeline stops its sound", async () => {
    const { store, audio, video } = await setup();
    act(() => store.getState().previewSource("m-music"));
    act(() => store.getState().setPlaying(true));
    expect(audio.getAttribute("src")).toContain("music");
    expect(audio.paused).toBe(false);
    expect(video.hasAttribute("src")).toBe(false);
    act(() => store.getState().backToTimeline());
    // At 0:00 the street picture has no linked sound and nothing else is on A1.
    expect(audio.paused).toBe(true);
    expect(audio.hasAttribute("src")).toBe(false);
    expect([audio, video].every(silent)).toBe(true);
  });

  it("preview mute reaches an element with nothing loaded", async () => {
    const { audio } = await setup();
    expect(audio.hasAttribute("src")).toBe(false);
    expect(audio.muted).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    expect(audio.muted).toBe(true);
  });
});
