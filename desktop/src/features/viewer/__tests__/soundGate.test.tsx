import { act, render } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import type { AudioDriver } from "../useScheduledAudio";
import { Viewer } from "../Viewer";

/*
 * Skyline +160 ms (L20): on the scheduled route the picture on screen waits for the sound. Started at Play, it ran
 * ahead by the sound's start latency for the whole clip. A seek or an edit during play starts the sound again, and
 * the picture holds again until it is heard.
 */
const fake = vi.hoisted(() => ({ heard: false, stalled: false, seeks: [] as number[] }));
vi.mock("../useScheduledAudio", async (orig) => ({
  ...(await orig<object>()),
  useScheduledRoute: () => true,
  // A driver while active, as the real hook: the clock starts it, a seek starts it again, heard when the test says.
  useScheduledAudio: (_api: unknown, _project: unknown, active: boolean) => {
    const ref = useRef<AudioDriver | null>(null);
    const made = useRef<AudioDriver | null>(null);
    if (!active) made.current = null;
    else
      made.current ??= {
        frameAt: () => null,
        seek: (f: number) => {
          fake.seeks.push(f);
          fake.heard = false;
        },
        ended: () => false,
        heard: () => fake.heard,
        stalled: () => fake.stalled,
        fresh: true,
      };
    ref.current = made.current;
    return ref;
  },
}));

const FPS = 30;
let frames: FrameRequestCallback[] = [];
/** One animation frame of the playback clock. */
const tick = () =>
  act(() => {
    const due = frames;
    frames = [];
    due.forEach((f) => f(performance.now()));
  });

beforeEach(() => {
  fake.heard = false;
  fake.stalled = false;
  fake.seeks = [];
  frames = [];
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((f) => {
    frames.push(f);
    return frames.length;
  });
  vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});
  const paused = new WeakMap<HTMLMediaElement, boolean>();
  vi.spyOn(HTMLMediaElement.prototype, "paused", "get").mockImplementation(function (this: HTMLMediaElement) {
    return paused.get(this) ?? true;
  });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
    paused.set(this, false);
    return Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    paused.set(this, true);
  });
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
});
afterEach(() => vi.restoreAllMocks());

describe("scheduled route: the picture starts with the sound", () => {
  it("holds the picture until the sound is heard, and again after a seek during play", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    act(() => store.setState({ frame: 13 * FPS }));
    const picture = () => document.querySelector<HTMLVideoElement>("video[data-layer]:not([data-standby])[src]")!;
    act(() => store.getState().setPlaying(true));
    tick();
    expect(fake.seeks).toEqual([13 * FPS]);
    expect(picture().paused).toBe(true);

    fake.heard = true;
    tick();
    expect(picture().paused).toBe(false);

    // A seek in the same clip during play: the sound starts again, and the playhead may not move on that tick.
    act(() => store.setState({ frame: 14 * FPS }));
    tick();
    expect(fake.seeks).toEqual([13 * FPS, 14 * FPS]);
    expect(picture().paused).toBe(true);

    fake.heard = true;
    tick();
    expect(picture().paused).toBe(false);
  });

  // vC2 runaway (L21+): a window 240 ms late held the playhead while the muted picture played on, +241 ms for good.
  it("pauses the picture where it is through an underrun's gap, never seeking it back, and goes on with the sound", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    act(() => store.setState({ frame: 13 * FPS }));
    const picture = () => document.querySelector<HTMLVideoElement>("video[data-layer]:not([data-standby])[src]")!;
    act(() => store.getState().setPlaying(true));
    tick();
    fake.heard = true;
    tick();
    const el = picture();
    expect(el.paused).toBe(false);
    const seeks: number[] = [];
    const proto = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime")!;
    // Played on past the held frame, as in the app: a paused element's rule (over 1 ms off) would seek it back.
    proto.set!.call(el, el.currentTime + 0.2);
    vi.spyOn(el, "currentTime", "set").mockImplementation((v: number) => {
      seeks.push(v);
      proto.set!.call(el, v);
    });

    fake.stalled = true;
    tick();
    expect(el.paused).toBe(true);
    // Held for a few frames: still no seek.
    tick();
    tick();
    expect(seeks).toEqual([]);

    fake.stalled = false;
    tick();
    expect(picture()).toBe(el);
    expect(el.paused).toBe(false);
    expect(seeks).toEqual([]);
    expect(fake.seeks).toEqual([13 * FPS]); // not a new start of the sound
  });
});
