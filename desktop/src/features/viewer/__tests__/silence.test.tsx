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
  return {
    store,
    unmount: view.unmount,
    /** The picture slot playing what is under the playhead (the first slot when there is none). */
    get video() {
      return document.querySelector<HTMLVideoElement>("video[data-active]") ?? document.querySelector("video")!;
    },
    /** The sound slot playing the extra sound clip (the first slot when there is none). */
    get audio() {
      return document.querySelector<HTMLAudioElement>("audio[data-active]") ?? document.querySelector("audio")!;
    },
  };
}

/** Every pooled element: pictures and sounds, active, standby and idle. */
const allMedia = () => [...document.querySelectorAll<HTMLMediaElement>("video, audio")];
const hasActive = (tag: "video" | "audio") => !!document.querySelector(`${tag}[data-active]`);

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
  expect(env.video.getAttribute("src")).toContain("product");
  expect(env.video.muted).toBe(true);
  return env;
}

describe("viewer silence", () => {
  it("muting A1 while playing pauses and mutes the sound element", async () => {
    const env = await playingOverProduct();
    const { store, audio, video } = env;
    await muteTrack(store, "t-a1", true);
    // The slot keeps its file loaded (a return is instant) but nothing in it can be heard.
    expect(hasActive("audio")).toBe(false);
    expect(audio.paused).toBe(true);
    expect(audio.muted).toBe(true);
    // The silent picture keeps playing; nothing is audible.
    expect(video.paused).toBe(false);
    expect(allMedia().filter((el) => el !== video).every(silent)).toBe(true);

    // Pausing afterwards leaves everything stopped, and preview unmute cannot bring the sound back.
    act(() => store.getState().setPlaying(false));
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    expect(allMedia().every(silent)).toBe(true);
  });

  it("unmuting A1 again reloads the sound at the playhead and plays it", async () => {
    const env = await playingOverProduct();
    const { store, audio } = env;
    await muteTrack(store, "t-a1", true);
    const plays = media.count(audio, "play");
    await muteTrack(store, "t-a1", false);
    // The same slot takes the sound back: still loaded, no refetch.
    expect(env.audio).toBe(audio);
    expect(audio.getAttribute("src")).toContain("interview");
    expect(audio.muted).toBe(false);
    expect(media.count(audio, "play")).toBe(plays + 1);
    // 0:13 on the timeline is 17 s into the interview (it starts at 0:06 with 10 s in).
    expect(audio.currentTime).toBeCloseTo(17);
  });

  it("playing past the end of the overlay at 0:20 hands sound back to the picture, with no orphan audio", async () => {
    const env = await setup();
    const { store } = env;
    act(() => store.setState({ frame: 19 * FPS }));
    act(() => store.getState().setPlaying(true));
    const audio = env.audio;
    expect(audio.paused).toBe(false);
    act(() => store.setState({ frame: 20 * FPS + 5 }));
    // The interview is the picture again and carries its own sound.
    const video = env.video;
    expect(video.getAttribute("src")).toContain("interview");
    expect(video.muted).toBe(false);
    expect(video.paused).toBe(false);
    // No sound slot has a clip: every one is stopped and muted, so the sound isn't doubled.
    expect(hasActive("audio")).toBe(false);
    expect(audio.paused).toBe(true);
    expect(allMedia().filter((el) => el !== video).every(silent)).toBe(true);

    act(() => store.getState().setPlaying(false));
    expect(video.paused).toBe(true);
    expect(allMedia().every(silent)).toBe(true);
  });

  it("a gap stops, mutes and hides the picture, and the next clip is already loaded", async () => {
    const env = await setup();
    const { store } = env;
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
    const video = env.video;
    expect(video.paused).toBe(false);
    act(() => store.setState({ frame: 5 * FPS }));
    // A real gap is black: no slot is active or on screen, and nothing plays or is heard.
    expect(hasActive("video")).toBe(false);
    expect(document.querySelector("video[data-visible]")).toBeNull();
    expect(video.paused).toBe(true);
    expect(video.muted).toBe(true);
    expect(allMedia().every(silent)).toBe(true);
    // Within two seconds of the next clip, a standby slot has it loaded at its first frame.
    act(() => store.setState({ frame: 7 * FPS }));
    const standby = [...document.querySelectorAll("video")].find((v) => v.getAttribute("src")?.includes("beach"));
    expect(standby).toBeDefined();
    expect(standby!.currentTime).toBe(0);
    expect(standby!.paused).toBe(true);
    // Playing on into the next clip plays that slot from its own start.
    act(() => store.setState({ frame: 8 * FPS }));
    expect(env.video).toBe(standby);
    expect(standby!.paused).toBe(false);
  });

  it("a play() that resolves after a pause does not restart playback", async () => {
    media.opts.deferPlay = true;
    const { store } = await setup();
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    act(() => store.getState().setPlaying(false));
    await media.resolvePending();
    expect(allMedia().every((el) => el.paused)).toBe(true);
  });

  it("a play() that resolves after the sound clip went away does not restart it", async () => {
    media.opts.deferPlay = true;
    const env = await setup();
    const { store } = env;
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    const audio = env.audio;
    await muteTrack(store, "t-a1", true);
    await media.resolvePending();
    expect(audio.paused).toBe(true);
    expect(allMedia().filter((el) => el.tagName === "AUDIO").every((el) => el.paused)).toBe(true);
  });

  it("a play() still pending at unmount does not start", async () => {
    media.opts.deferPlay = true;
    const { store, unmount } = await setup();
    act(() => store.setState({ frame: 13 * FPS }));
    act(() => store.getState().setPlaying(true));
    const els = allMedia();
    unmount();
    await media.resolvePending();
    expect(els.every((el) => el.paused)).toBe(true);
  });

  it("unmounting while playing pauses both elements", async () => {
    const { video, audio, unmount } = await playingOverProduct();
    const els = allMedia();
    unmount();
    expect(video.paused).toBe(true);
    expect(audio.paused).toBe(true);
    expect(els.every((el) => el.paused)).toBe(true);
  });

  it("going back from a playing source file to the timeline stops its sound", async () => {
    const env = await setup();
    const { store } = env;
    act(() => store.getState().previewSource("m-music"));
    act(() => store.getState().setPlaying(true));
    const audio = env.audio;
    expect(audio.getAttribute("src")).toContain("music");
    expect(audio.paused).toBe(false);
    expect(hasActive("video")).toBe(false);
    act(() => store.getState().backToTimeline());
    // At 0:00 the street picture has no linked sound and nothing else is on A1.
    expect(hasActive("audio")).toBe(false);
    expect(audio.paused).toBe(true);
    expect(allMedia().every(silent)).toBe(true);
  });

  it("preview mute reaches an element with nothing loaded", async () => {
    const { audio } = await setup();
    expect(audio.hasAttribute("src")).toBe(false);
    expect(audio.muted).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Mute preview" }));
    expect(audio.muted).toBe(true);
  });
});
