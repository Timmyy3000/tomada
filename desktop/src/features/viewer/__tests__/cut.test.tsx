import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import type { Clip } from "../../../domain/types";
import { Viewer } from "../Viewer";

const FPS = 30;

/** The picture on screen: the opaque pooled slot (or, for a single-element viewer, its one shown element). */
const visible = () =>
  document.querySelector<HTMLVideoElement>("video[data-visible]") ??
  (document.querySelector("video[data-slot]") ? null : document.querySelector<HTMLVideoElement>("video:not([hidden])"));

/**
 * A model of real media elements, enough to tell what is on screen: a new `src` empties the
 * element (readyState 0, nothing to draw) until it decodes `loadFrames` frames later; a seek
 * keeps the old frame up (seeking) until it lands `seekFrames` later. jsdom has none of this.
 */
function mediaModel({ loadFrames, seekFrames }: { loadFrames: number; seekFrames: number }) {
  interface State {
    ready: number;
    seeking: boolean;
    time: number;
    loadIn: number;
    seekIn: number;
  }
  const states = new WeakMap<HTMLMediaElement, State>();
  const st = (el: HTMLMediaElement) => {
    let s = states.get(el);
    if (!s) states.set(el, (s = { ready: 0, seeking: false, time: 0, loadIn: -1, seekIn: -1 }));
    return s;
  };
  const proto = HTMLMediaElement.prototype;
  vi.spyOn(proto, "readyState", "get").mockImplementation(function (this: HTMLMediaElement) {
    return st(this).ready;
  });
  vi.spyOn(proto, "seeking", "get").mockImplementation(function (this: HTMLMediaElement) {
    return st(this).seeking;
  });
  vi.spyOn(proto, "seekable", "get").mockImplementation(function (this: HTMLMediaElement) {
    return { length: st(this).ready > 0 ? 1 : 0, start: () => 0, end: () => 1e6 } as TimeRanges;
  });
  vi.spyOn(proto, "currentTime", "get").mockImplementation(function (this: HTMLMediaElement) {
    return st(this).time;
  });
  vi.spyOn(proto, "currentTime", "set").mockImplementation(function (this: HTMLMediaElement, v: number) {
    const s = st(this);
    s.time = v;
    if (s.ready > 0) {
      s.seeking = true;
      s.seekIn = seekFrames;
      this.dispatchEvent(new Event("seeking"));
    }
  });
  vi.spyOn(proto, "play").mockResolvedValue(undefined);
  vi.spyOn(proto, "pause").mockImplementation(() => {});
  vi.spyOn(proto, "load").mockImplementation(() => {});
  // A new source resets the element synchronously, as the load algorithm does.
  const setAttr = Element.prototype.setAttribute;
  vi.spyOn(Element.prototype, "setAttribute").mockImplementation(function (this: Element, name: string, value: string) {
    const changed = this instanceof HTMLMediaElement && name === "src" && this.getAttribute("src") !== value;
    setAttr.call(this, name, value);
    if (changed) {
      const s = st(this as HTMLMediaElement);
      Object.assign(s, { ready: 0, seeking: false, loadIn: loadFrames, seekIn: -1 });
      this.dispatchEvent(new Event("emptied"));
    }
  });
  return {
    /** One display frame passes: pending loads and seeks count down and finish. */
    tick() {
      for (const el of document.querySelectorAll<HTMLMediaElement>("video, audio")) {
        const s = st(el);
        if (s.loadIn > 0 && --s.loadIn === 0) {
          s.ready = 1;
          el.dispatchEvent(new Event("loadedmetadata"));
          if (s.seeking) {
            s.seekIn = seekFrames;
          } else {
            s.ready = 4;
            el.dispatchEvent(new Event("loadeddata"));
          }
        } else if (s.seekIn > 0 && --s.seekIn === 0) {
          s.seeking = false;
          s.ready = 4;
          el.dispatchEvent(new Event("seeked"));
        }
      }
    },
    /** What the viewer presents: the opaque picture slot, if it has a frame to draw. */
    presented(): "frame" | "black" {
      const v = visible();
      if (!v || !v.getAttribute("src")) return "black";
      // A seeking element still draws its last frame; an emptied one draws nothing.
      return st(v).ready >= 2 || (st(v).seeking && st(v).loadIn <= 0) ? "frame" : "black";
    },
    srcOf: () => visible()?.getAttribute("src") ?? null,
  };
}

async function setup(clips: Clip[], frame: number) {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, clips } }, frame })));
  return store;
}

const twoClips = (gap = 0): Clip[] => [
  { id: "c-a", trackId: "t-v1", assetId: "m-street", start: 0, sourceIn: 0, duration: 5 * FPS },
  { id: "c-b", trackId: "t-v1", assetId: "m-beach", start: 5 * FPS + gap, sourceIn: 2 * FPS, duration: 5 * FPS },
];

beforeEach(() => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
});
afterEach(() => vi.restoreAllMocks());

describe("presented frames across a cut", () => {
  // Loading takes 6 frames (200 ms) and a seek 2: slow enough that a single reloading element shows black.
  const timing = { loadFrames: 6, seekFrames: 2 };

  it("plays across a cut between two files with no black or empty frame", async () => {
    const m = mediaModel(timing);
    const store = await setup(twoClips(), 3 * FPS);
    for (let i = 0; i < 10; i++) act(() => m.tick());
    act(() => store.getState().setPlaying(true));
    const samples: { frame: number; shown: string; src: string | null }[] = [];
    for (let f = 3 * FPS; f <= 7 * FPS; f++) {
      act(() => store.setState({ frame: f }));
      samples.push({ frame: f, shown: m.presented(), src: m.srcOf() });
      act(() => m.tick());
    }
    expect(samples.filter((s) => s.shown === "black")).toEqual([]);
    // The cut lands on time: the first frame of the incoming clip is beach, not a held street frame.
    expect(samples.find((s) => s.frame === 5 * FPS)!.src).toContain("beach");
    expect(samples.find((s) => s.frame === 5 * FPS - 1)!.src).toContain("street");
  });

  it("holds the last frame, never black, when a paused seek lands in another clip", async () => {
    const m = mediaModel(timing);
    const store = await setup(twoClips(), 1 * FPS);
    for (let i = 0; i < 10; i++) act(() => m.tick());
    // Jump far past the lookahead, so the incoming clip was not preloaded.
    act(() => store.getState().seek(8 * FPS));
    const seen: string[] = [];
    for (let i = 0; i < 12; i++) {
      seen.push(`${m.presented()}:${m.srcOf()}`);
      act(() => m.tick());
    }
    expect(seen.some((s) => s.startsWith("black"))).toBe(false);
    // The street frame stays up until beach has decoded, then beach is shown.
    expect(seen[0]).toContain("street");
    expect(seen.at(-1)).toContain("beach");
  });

  it("is black in a real gap on the timeline, and the clip after it starts on time", async () => {
    const m = mediaModel(timing);
    const store = await setup(twoClips(FPS), 4 * FPS);
    for (let i = 0; i < 10; i++) act(() => m.tick());
    act(() => store.getState().setPlaying(true));
    const shown = new Map<number, string>();
    for (let f = 4 * FPS; f <= 7 * FPS; f++) {
      act(() => store.setState({ frame: f }));
      shown.set(f, `${m.presented()}:${m.srcOf()}`);
      act(() => m.tick());
    }
    for (let f = 5 * FPS; f < 6 * FPS; f++) expect(shown.get(f)).toBe("black:null");
    expect(shown.get(5 * FPS - 1)).toContain("street");
    expect(shown.get(6 * FPS)).toContain("beach");
    for (let f = 6 * FPS; f <= 7 * FPS; f++) expect(shown.get(f)!.startsWith("frame")).toBe(true);
  });

  it("a paused viewer at the end has frame 0 decoded, so play from the end shows a frame at once", async () => {
    const m = mediaModel(timing);
    const store = await setup(twoClips(), 10 * FPS);
    for (let i = 0; i < 10; i++) act(() => m.tick());
    expect(m.presented()).toBe("black"); // past the last clip: a real gap
    act(() => store.setState({ frame: 0 }));
    expect(m.presented()).toBe("frame");
    expect(m.srcOf()).toContain("street");
  });
});
