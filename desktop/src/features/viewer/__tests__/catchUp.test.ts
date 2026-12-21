import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useCatchUp } from "../Viewer";

/*
 * L21: on the scheduled route a picture's steady offset from the sound (vB -63 ms, the element's start latency) is
 * played off once per start with a rate of 1 ± 0.1, never a seek; one needing more than 1 s is left alone.
 */
const FPS = 30;
let now = 0;
let el: { currentTime: number; paused: boolean; seeking: boolean; playbackRate: number };

beforeEach(() => {
  now = 0;
  el = { currentTime: 0, paused: false, seeking: false, playbackRate: 1 };
  vi.spyOn(performance, "now").mockImplementation(() => now);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** Plays `frames` frames from `from`, the element `offset` seconds off the playhead (mid-frame, as it runs). */
function play(view: { rerender: (p: { time: number; active: boolean }) => void }, from: number, frames: number, offset: number, active = true) {
  for (let i = 0; i < frames; i++) {
    now += 1000 / FPS;
    const time = (from + i) / FPS;
    el.currentTime = time + 0.5 / FPS + offset;
    view.rerender({ time, active });
  }
}

function setup(active = true) {
  const ref = { current: el as unknown as HTMLVideoElement };
  return renderHook(({ time, active }: { time: number; active: boolean }) => useCatchUp(ref, time, active, "vB", FPS), { initialProps: { time: 0, active } });
}

describe("picture catch-up on the scheduled route", () => {
  it("plays a 63 ms lag off at 1.1 for 0.63 s, then back to 1, once per start", () => {
    const view = setup();
    // Settling (0.5 s): nothing measured yet.
    play(view, 0, 14, -0.063);
    expect(el.playbackRate).toBe(1);
    play(view, 14, 11, -0.063); // 10 frames past 0.5 s, the first on its edge
    expect(el.playbackRate).toBeCloseTo(1.1, 6);
    vi.advanceTimersByTime(629);
    expect(el.playbackRate).toBeCloseTo(1.1, 6);
    vi.advanceTimersByTime(1);
    expect(el.playbackRate).toBe(1);
    // Still off later in the same start: left alone (no hunting).
    play(view, 25, 40, -0.063);
    expect(el.playbackRate).toBe(1);
    // A new start (a seek closes and opens the gate) measures again.
    view.rerender({ time: 65 / FPS, active: false });
    play(view, 65, 30, 0.05);
    expect(el.playbackRate).toBeCloseTo(0.9, 6);
  });

  it("leaves a picture within a frame alone", () => {
    const view = setup();
    play(view, 0, 40, -0.02);
    expect(el.playbackRate).toBe(1);
  });

  it("leaves an offset that needs more than 1 s of catch-up alone: no seek, no rate", () => {
    const view = setup();
    play(view, 0, 40, -0.15);
    expect(el.playbackRate).toBe(1);
  });

  // Picture elements are reused across clips: a catch-up cut short must not carry its rate into what plays next.
  it("a stop in the middle of a catch-up puts the rate back at once, and its timer never fires later", () => {
    const view = setup();
    play(view, 0, 25, -0.063);
    expect(el.playbackRate).toBeCloseTo(1.1, 6);
    vi.advanceTimersByTime(300);
    view.rerender({ time: 25 / FPS, active: false });
    expect(el.playbackRate).toBe(1);
    // Whatever sets the reused element's rate next, the stopped catch-up's timer leaves it alone.
    el.playbackRate = 0.9;
    vi.advanceTimersByTime(630);
    expect(el.playbackRate).toBe(0.9);
  });

  it("an unmount in the middle of a catch-up puts the rate back, and its timer never fires later", () => {
    const view = setup();
    play(view, 0, 25, -0.063);
    expect(el.playbackRate).toBeCloseTo(1.1, 6);
    vi.advanceTimersByTime(300);
    view.unmount();
    expect(el.playbackRate).toBe(1);
    // Another clip's player sets its own rate on the reused element: the old timer leaves it alone.
    el.playbackRate = 0.9;
    vi.advanceTimersByTime(630);
    expect(el.playbackRate).toBe(0.9);
  });

  it("does nothing off the scheduled route", () => {
    const view = setup(false);
    play(view, 0, 40, -0.063, false);
    expect(el.playbackRate).toBe(1);
  });
});
