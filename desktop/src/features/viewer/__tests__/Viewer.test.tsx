import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { assignElements, assignSlots, isCut, MAX_LAYERS, nextPictures, nextVoices, pictureAt, picturesAt, seekTime, shouldSeek, sourceRange, STANDBY_VOICES } from "../playback";
import { mixAt } from "../../../domain/mix";
import { Viewer } from "../Viewer";

const FPS = 30;

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  return store;
}

describe("Viewer", () => {
  it("play button label follows state", async () => {
    const store = await setup();
    const play = screen.getByRole("button", { name: "Play" });
    fireEvent.click(play);
    expect(store.getState().playing).toBe(true);
    expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();
    act(() => store.getState().setPlaying(false));
    expect(screen.getByRole("button", { name: "Play" })).toBeInTheDocument();
  });

  it("steps one frame with arrow keys while the viewer has focus", async () => {
    const store = await setup();
    act(() => store.getState().seek(12 * FPS));
    const viewer = screen.getByLabelText("Timeline viewer");
    viewer.focus();
    fireEvent.keyDown(viewer, { key: "ArrowRight" });
    expect(store.getState().frame).toBe(12 * FPS + 1);
    fireEvent.keyDown(viewer, { key: "ArrowLeft" });
    fireEvent.keyDown(viewer, { key: "ArrowLeft" });
    expect(store.getState().frame).toBe(12 * FPS - 1);
    fireEvent.click(screen.getByRole("button", { name: "Next frame" }));
    expect(store.getState().frame).toBe(12 * FPS);
  });

  it("scrub slider supports frame, second and end keys", async () => {
    const store = await setup();
    const slider = screen.getByRole("slider", { name: "Playhead" });
    expect(slider).toHaveAttribute("aria-valuetext", "0:00 of 0:32");
    fireEvent.keyDown(slider, { key: "ArrowRight" });
    expect(store.getState().frame).toBe(1);
    fireEvent.keyDown(slider, { key: "PageUp" });
    expect(store.getState().frame).toBe(1 + FPS);
    fireEvent.keyDown(slider, { key: "End" });
    expect(store.getState().frame).toBe(32 * FPS);
    expect(slider).toHaveAttribute("aria-valuetext", "0:32 of 0:32");
    fireEvent.keyDown(slider, { key: "Home" });
    expect(store.getState().frame).toBe(0);
  });

  it("F toggles the expanded viewer", async () => {
    const store = await setup();
    fireEvent.keyDown(window, { key: "f" });
    expect(store.getState().expanded).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Back to editing" }));
    expect(store.getState().expanded).toBe(false);
    expect(screen.getByRole("button", { name: "Expand viewer" })).toBeInTheDocument();
  });

  it("marks in and out on Source, adds the range at the playhead and returns to the timeline", async () => {
    const store = await setup();
    act(() => {
      store.getState().seek(12 * FPS);
      store.getState().previewSource("m-harbor");
    });
    expect(screen.getByLabelText("Source viewer, harbor.mp4")).toBeInTheDocument();
    expect(screen.getByText("harbor.mp4")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Back to the film" })).toHaveAttribute("title", "Back to 0:12 in the film");
    // Without marks the whole 12 s file is offered.
    expect(screen.getByRole("button", { name: "Add 12 s at 0:12" })).toBeInTheDocument();

    act(() => store.getState().seek(4 * FPS));
    fireEvent.keyDown(window, { key: "i" });
    act(() => store.getState().seek(10 * FPS));
    fireEvent.keyDown(window, { key: "o" });
    expect(store.getState().source).toMatchObject({ markIn: 4 * FPS, markOut: 10 * FPS });
    expect(screen.getByText(/Start 0:04 · End 0:10/)).toBeInTheDocument();

    const before = store.getState().project!.sequence.clips.length;
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Add 6 s at 0:12" })));
    const s = store.getState();
    expect(s.playTarget).toBe("timeline");
    expect(s.frame).toBe(12 * FPS);
    const clips = s.project!.sequence.clips;
    const harbor = s.project!.media.find((m) => m.id === "m-harbor")!;
    const added = clips.slice(before);
    // Picture, plus a linked sound clip on A1 when the file has sound.
    expect(added).toHaveLength(harbor.hasAudio ? 2 : 1);
    const pic = added[0]!;
    expect(pic).toMatchObject({ assetId: "m-harbor", start: 12 * FPS, sourceIn: 4 * FPS, duration: 6 * FPS });
    // V1 and V2 are busy at 0:12, and A1 and the music on A2 under it: new V3 and A3 are made, nothing stacks.
    expect(pic.trackId).toBe("t-v3");
    if (harbor.hasAudio) expect(added[1]).toMatchObject({ trackId: "t-a3", linkId: pic.linkId });
    expect(s.project!.sequence.tracks.map((t) => t.ref)).toEqual(["V3", "V2", "V1", "A1", "A2", "A3"]);
    expect(s.toast?.text).toBe("Added harbor.mp4 at 0:12");
    expect(s.selectedClipIds).toEqual(added.map((c) => c.id));
  });

  it("Back to the film restores the timeline frame and inserts nothing", async () => {
    const store = await setup();
    act(() => {
      store.getState().seek(5 * FPS);
      store.getState().previewSource("m-beach");
      store.getState().seek(3 * FPS);
    });
    const before = store.getState().project!.sequence.clips.length;
    fireEvent.click(screen.getByRole("button", { name: "Back to the film" }));
    expect(store.getState()).toMatchObject({ playTarget: "timeline", frame: 5 * FPS });
    expect(store.getState().project!.sequence.clips).toHaveLength(before);
  });

  it("shows the demo media hint when a file fails to load", async () => {
    await setup();
    const video = document.querySelector("video")!;
    fireEvent.error(video);
    expect(screen.getByText("Demo media isn’t generated yet. Run bun run fixtures:media.")).toBeInTheDocument();
  });

  it("shows a neutral empty state with nothing on the timeline", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().createProject("Empty one", "~/Tomada");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    expect(screen.getByText("Nothing on the timeline yet")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play" })).toBeDisabled();
  });
});

describe("preview mix", () => {
  const amp = (db: number) => 10 ** (db / 20);
  const flat = { gains: [], fadeIn: 0, fadeOut: 0, gainDb: 0 };
  const A3 = { id: "t-a3", ref: "A3", role: "effects" as const, initialRole: "effects" as const, hidden: false, muted: false, locked: false, soloed: false, color: null };

  // MCP Test rev 2: under a b-roll cutaway the founder heard only one of dialogue, music and effects.
  async function cutaway(withBroll: boolean) {
    const store = await setup();
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        const tracks = [...seq.tracks.map((t) => (t.id === "t-a1" ? { ...t, role: "dialogue" as const } : t.id === "t-a2" ? { ...t, duck: { by: ["dialogue" as const], depthDb: -12, attack: 0, recovery: 0 } } : t)), A3];
        const clips = [
          ...(withBroll ? [{ id: "vSky", trackId: "t-v2", assetId: "m-product", start: 0, sourceIn: 30, duration: 300 }] : []),
          { id: "vA", trackId: "t-v1", assetId: "m-interview", start: 0, sourceIn: 60, duration: 300 },
          { id: "aA", trackId: "t-a1", assetId: "m-interview", start: 0, sourceIn: 60, duration: 300, levels: { ...flat, gainDb: 10 } },
          { id: "aMusic", trackId: "t-a2", assetId: "m-music", start: 0, sourceIn: 0, duration: 300, levels: { ...flat, gainDb: -10 } },
          { id: "sfx", trackId: "t-a3", assetId: "m-music", start: 90, sourceIn: 0, duration: 30, levels: flat },
        ];
        return { project: { ...s.project!, sequence: { ...seq, tracks, clips } }, frame: 100 };
      }),
    );
    const sounding = [...document.querySelectorAll("audio")].filter((a) => a.getAttribute("src"));
    return { video: document.querySelector("video")!, sounding };
  }

  it("plays dialogue, music and effects together under b-roll, each at the engine's level", async () => {
    const { video, sounding } = await cutaway(true);
    // Three sounds on three elements; without Web Audio (jsdom) the level is the element volume, capped at full.
    expect(sounding).toHaveLength(3);
    expect(sounding.map((a) => a.volume).sort()).toEqual([expect.closeTo(amp(-10) * amp(-12), 9), 1, 1]);
    expect(video.muted).toBe(true);
  });

  it("plays the talking head's dialogue on a sound element too, so a cutaway coming or going moves no sound", async () => {
    const { video, sounding } = await cutaway(false);
    expect(video.muted).toBe(true);
    expect(sounding).toHaveLength(3);
  });
});

describe("picture layers", () => {
  const videos = () => [...document.querySelectorAll("video")].filter((v) => v.hasAttribute("src"));

  it("shows an inset over the picture below it, each where the engine draws it", async () => {
    const store = await setup();
    act(() => store.getState().seek(13 * FPS));
    // c-product: 16:9 at 38 %, 520 px right of centre, over the interview.
    const [under, inset] = ["interview", "product"].map((n) => videos().find((v) => v.getAttribute("src")!.includes(n))!);
    expect(under!.style.zIndex).toBe("0");
    expect(under!.style.left).toBe("0%");
    expect(under!.style.width).toBe("100%");
    expect(inset!.style.zIndex).toBe("1");
    expect(parseFloat(inset!.style.left)).toBeCloseTo((520 / 1920) * 100, 3);
    expect(inset!.style.width).toBe("100%");
    expect(inset!.style.transform).toBe("rotate(0deg) scale(0.38)");
    // Only the top layer could carry sound; the product is silent, so both are muted.
    expect(under!.muted).toBe(true);
    expect(inset!.muted).toBe(true);
  });

  it("keeps a layer's element when the layer above it comes and goes", async () => {
    const store = await setup();
    act(() => store.getState().seek(11 * FPS));
    const before = videos().find((v) => v.getAttribute("src")!.includes("interview"));
    act(() => store.getState().seek(13 * FPS));
    expect(videos().find((v) => v.getAttribute("src")!.includes("interview"))).toBe(before);
  });

  it("looks 2 s ahead for the next top pictures that cut, at the time each starts, an image too", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const { sequence: seq, media } = store.getState().project!;
    const total = 32 * FPS;
    const next = (s: number) => nextPictures(seq, media, Math.round(s * FPS), total)[0] ?? null;
    expect(next(3)).toBeNull(); // the interview is 3 s away
    expect(next(4.5)?.clip.id).toBe("c-interview");
    expect(next(4.5)?.time).toBeCloseTo(10); // its source in
    expect(next(10.5)?.clip.id).toBe("c-product"); // the inset becomes the top picture
    expect(next(18.5)?.clip.id).toBe("c-interview"); // and when it ends, the interview is on top again
    expect(next(25)?.clip.id).toBe("c-still"); // an image: a large photo takes a moment to load
    expect(next(32)?.clip.id).toBe("c-street"); // at the end, play restarts from the top
    // Two cuts inside the lead (a 1 s inset): both load ahead, in order.
    const short = { ...seq, clips: seq.clips.map((c) => (c.id === "c-product" ? { ...c, duration: FPS } : c)) };
    expect(nextPictures(short, media, Math.round(11.5 * FPS), total).map((l) => l.clip.id)).toEqual(["c-product", "c-interview"]);
  });

  it(`decodes the top ${MAX_LAYERS} layers and says the rest are in the export`, async () => {
    const store = await setup();
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        const at = 13 * FPS;
        const extra = [3, 4, 5].map((k) => ({ id: `t-v${k}`, ref: `V${k}`, role: "video" as const, initialRole: "video" as const, hidden: false, muted: false, locked: false, soloed: false, color: null }));
        const insets = extra.map((t, i) => ({ id: `c-in${i}`, trackId: t.id, assetId: "m-product", start: at, sourceIn: 0, duration: 30, transform: { x: -400 + 200 * i, scale: 20 } }));
        return { project: { ...s.project!, sequence: { ...seq, tracks: [...extra.reverse(), ...seq.tracks], clips: [...seq.clips, ...insets] } }, frame: at };
      }),
    );
    const p = store.getState().project!;
    expect(picturesAt(p.sequence, p.media, 13 * FPS)).toHaveLength(5);
    expect(videos()).toHaveLength(MAX_LAYERS);
    expect(screen.getByText(/Preview shows the top 3 picture layers here\. 2 more are in the export\./)).toBeInTheDocument();
  });
});

describe("playback model", () => {
  it("draws the topmost visible picture and honours hidden and muted tracks", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    const at13 = pictureAt(p.sequence, p.media, 13 * FPS)!;
    expect(at13.clip.id).toBe("c-product");
    expect(at13.time).toBeCloseTo(1);
    const hidden = { ...p.sequence, tracks: p.sequence.tracks.map((t) => (t.ref === "V2" ? { ...t, hidden: true } : t)) };
    const under = pictureAt(hidden, p.media, 13 * FPS)!;
    expect(under.clip.id).toBe("c-interview");
    expect(under.time).toBeCloseTo(17); // 13 - 6 + 10 s source in
    const heard = (seq: typeof hidden) => mixAt(seq, p.media, 13 * FPS).voices.map((v) => v.clip.id);
    expect(heard(hidden)).toContain("c-interview-a");
    const muted = { ...hidden, tracks: hidden.tracks.map((t) => (t.ref === "A1" ? { ...t, muted: true } : t)) };
    expect(heard(muted)).not.toContain("c-interview-a");
    expect(pictureAt({ ...p.sequence, clips: [] }, p.media, 0)).toBeNull();
  });

  it("solo silences other sound tracks; mute wins over solo", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    // The fixture's music is c-music on A2, under 13 s. V2 hidden so the interview picture (its sound on A1) is on top.
    const seq = { ...p.sequence, tracks: p.sequence.tracks.map((t) => (t.ref === "V2" ? { ...t, hidden: true } : t)) };
    const at = 13 * FPS;
    const heard = (q: typeof seq) => mixAt(q, p.media, at).voices.map((v) => v.clip.id).sort();
    expect(heard(seq)).toEqual(["c-interview-a", "c-music"]);

    const soloA2 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-a2" ? { ...t, soloed: true } : t)) };
    expect(heard(soloA2)).toEqual(["c-music"]);

    const soloA1 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-a1" ? { ...t, soloed: true } : t)) };
    expect(heard(soloA1)).toEqual(["c-interview-a"]);

    const soloMuted = { ...soloA1, tracks: soloA1.tracks.map((t) => (t.id === "t-a1" ? { ...t, muted: true } : t)) };
    expect(heard(soloMuted)).toEqual([]);
  });

  it("keeps a playing voice on its sound element and gives new ones the free elements", () => {
    expect(assignSlots([null, null, null], ["a", "b"])).toEqual(["a", "b", null]);
    expect(assignSlots(["a", "b", null], ["c", "b"])).toEqual(["c", "b", null]);
    expect(assignSlots(["a", "b", "c"], ["b", "d", "e"])).toEqual(["d", "b", "e"]);
    expect(assignSlots(["a", null], ["a", "b", "c"])).toEqual(["a", "b"]);
  });

  it("hands a split joint's element to the clip running on, and to one element only", () => {
    const at = (key: string, start: number, sourceIn: number) => ({ key, shown: { assetId: "m", start, sourceIn, duration: 10 } });
    const shown = (t: { shown: { assetId: string } }) => t.shown;
    const a1 = at("a1", 0, 0);
    const a2 = at("a2", 10, 10); // runs straight on from a1
    const b = at("b", 0, 50);
    expect(assignElements([a1, b, undefined], [b, a2], shown).map((t) => t?.key)).toEqual(["a2", "b", undefined]);
    // Two elements both showing what a2 runs on from (a stacked copy): a2 takes one of them, never both.
    const copy = { ...a1, key: "a1-copy" };
    const out = assignElements([a1, copy, undefined], [a2], shown).map((t) => t?.key);
    expect(out.filter((k) => k === "a2")).toHaveLength(1);
  });

  it("loads the next sounds in standby before they start, never one running on from a heard sound", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    const seq = p.sequence;
    const total = 30 * FPS;
    const heard = (f: number) => mixAt(seq, p.media, f).voices;
    // The interview's sound starts at 0:06, 10 s into its file: loaded from 0:04 on, not before.
    const next = nextVoices(seq, p.media, 5 * FPS, total, heard(5 * FPS));
    expect(next.map((v) => [v.clip.id, v.time])).toEqual([["c-interview-a", 10]]);
    expect(nextVoices(seq, p.media, 3 * FPS, total, heard(3 * FPS))).toEqual([]);
    // Split at 0:10: the second half runs straight on from the first, which hands it its element at the joint.
    const first = seq.clips.find((c) => c.id === "c-interview-a")!;
    const cut = 4 * FPS;
    const split = {
      ...seq,
      clips: [...seq.clips.filter((c) => c !== first), { ...first, duration: cut }, { ...first, id: "c-interview-b", start: first.start + cut, sourceIn: first.sourceIn + cut, duration: first.duration - cut }],
    };
    const f = 9 * FPS;
    expect(nextVoices(split, p.media, f, total, mixAt(split, p.media, f).voices).map((v) => v.clip.id)).toEqual([]);
    expect(STANDBY_VOICES).toBeGreaterThan(0);
  });

  it("uses the whole file when no marks are set", () => {
    expect(sourceRange(null, null, 360)).toEqual({ start: 0, end: 360 });
    expect(sourceRange(30, null, 360)).toEqual({ start: 30, end: 360 });
    expect(sourceRange(30, 90, 360)).toEqual({ start: 30, end: 90 });
  });
});

describe("review fix: playback across cuts", () => {
  it("tells a source jump from a plain split joint", () => {
    const a = { assetId: "m", start: 180, sourceIn: 300, duration: 90 };
    expect(isCut(a, { assetId: "m", start: 270, sourceIn: 390, duration: 90 })).toBe(false); // razor joint
    expect(isCut(a, { assetId: "m", start: 270, sourceIn: 391, duration: 90 })).toBe(true); // one frame removed
    expect(isCut(a, { assetId: "n", start: 270, sourceIn: 390, duration: 90 })).toBe(true); // another file
    expect(isCut(a, { ...a })).toBe(false); // same clip, new object
    // While playing, a cut always seeks; otherwise drift up to 0.75 s is tolerated.
    expect(shouldSeek(true, true, 13.0, 13.01)).toBe(true);
    expect(shouldSeek(false, true, 10.0, 10.17)).toBe(false);
    expect(shouldSeek(false, true, 5.0, 5.7)).toBe(false);
    expect(shouldSeek(false, true, 5.0, 5.8)).toBe(true);
    expect(shouldSeek(false, false, 10.0, 10.01)).toBe(true);
    // Paused at the time it asked for, landed or still seeking: asking again would restart the seek.
    expect(shouldSeek(false, false, 73.1, 73.1)).toBe(false);
    expect(shouldSeek(false, false, 73.1, 73.1, true)).toBe(false);
    // A seek still decoding is never restarted by drift (sparse keyframes: MCP Test 0:24 stayed black).
    expect(shouldSeek(false, true, 5.0, 8.0, true)).toBe(false);
    expect(shouldSeek(true, true, 5.0, 8.0, true)).toBe(true);
  });

  async function playAcross(gapFrames: number) {
    vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
    const store = await setup();
    // Interview split at 0:09 on V1, its second part starting `gapFrames` later in the source.
    act(() =>
      store.setState((s) => ({
        project: {
          ...s.project!,
          sequence: {
            ...s.project!.sequence,
            clips: [
              { id: "c-a", trackId: "t-v1", assetId: "m-interview", start: 180, sourceIn: 300, duration: 90 },
              { id: "c-b", trackId: "t-v1", assetId: "m-interview", start: 270, sourceIn: 390 + gapFrames, duration: 90 },
            ],
          },
        },
        frame: 260,
      })),
    );
    // Every picture element's seeks: at a real cut the standby element, already seeked, takes over.
    const proto = HTMLMediaElement.prototype;
    const real = Object.getOwnPropertyDescriptor(proto, "currentTime")!;
    const now = new WeakMap<HTMLMediaElement, number>();
    const seeks = new Map<HTMLMediaElement, number[]>();
    Object.defineProperty(proto, "currentTime", {
      configurable: true,
      get(this: HTMLMediaElement) {
        return now.get(this) ?? 0;
      },
      set(this: HTMLMediaElement, v: number) {
        seeks.set(this, [...(seeks.get(this) ?? []), v]);
        now.set(this, v);
      },
    });
    try {
      act(() => store.setState({ playing: true, frame: 261 }));
      const playing = [...document.querySelectorAll("video")].find((v) => v.getAttribute("src") && !v.dataset.standby)!;
      const standby = document.querySelector<HTMLVideoElement>("video[data-standby]");
      seeks.delete(playing); // its catch-up seek on starting to play; the standby keeps its pre-seek
      now.set(playing, 13.0 - 0.01); // the element has played up to just before the joint
      act(() => store.setState({ frame: 270 }));
      const shown = [...document.querySelectorAll("video")].find((v) => v.getAttribute("src") && !v.dataset.standby)!;
      return { seeks: seeks.get(shown) ?? [], fromStandby: !!standby && shown === standby };
    } finally {
      Object.defineProperty(proto, "currentTime", real);
      vi.restoreAllMocks();
    }
  }

  it("does not seek at a razor joint over contiguous source", async () => {
    const r = await playAcross(0);
    expect(r.seeks).toEqual([]);
    expect(r.fromStandby).toBe(false); // the same element carries on
  });

  it("seeks past a removed stretch shorter than the drift tolerance", async () => {
    const r = await playAcross(3);
    expect(r.seeks).toEqual([seekTime(13.1)]);
    expect(r.fromStandby).toBe(true); // seeked before the cut, so the cut shows a ready element
  });

  it("seeks past a single removed frame", async () => {
    const { seeks, fromStandby } = await playAcross(1);
    expect(fromStandby).toBe(true);
    expect(seeks).toHaveLength(1);
    expect(seeks[0]).toBeCloseTo(seekTime(391 / 30), 5);
  });

  it("never restarts a seek that is still decoding, then corrects drift once it lands", async () => {
    // MCP Test 0:24: a seek into a file with sparse keyframes takes ~0.3 s; re-seeking on every
    // frame of drift restarted it until the clip was over, and the viewer stayed black.
    vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
    const store = await setup();
    act(() =>
      store.setState((s) => ({
        project: { ...s.project!, sequence: { ...s.project!.sequence, clips: [{ id: "c-a", trackId: "t-v1", assetId: "m-interview", start: 180, sourceIn: 300, duration: 300 }] } },
        frame: 200,
      })),
    );
    const video = document.querySelector("video")!;
    let now = 0;
    let seeking = false;
    const seeks: number[] = [];
    Object.defineProperty(video, "currentTime", { configurable: true, get: () => now, set: (v: number) => (seeks.push(v), (now = v)) });
    Object.defineProperty(video, "seeking", { configurable: true, get: () => seeking });
    act(() => store.setState({ playing: true, frame: 201 }));
    seeks.length = 0;
    // The seek has not landed: the element still reports the old position, 2 s behind the playhead.
    now = (201 - 180 + 300) / 30;
    seeking = true;
    for (const f of [215, 230, 245, 261]) act(() => store.setState({ frame: f }));
    expect(seeks).toEqual([]);
    // Landed, still behind by more than the tolerance: exactly one correcting seek.
    seeking = false;
    act(() => store.setState({ frame: 262 }));
    expect(seeks).toHaveLength(1);
    expect(seeks[0]).toBeCloseTo(seekTime((262 - 180 + 300) / 30), 5);
    // Within the tolerance afterwards: left to play.
    now = seeks[0]! - 0.3;
    act(() => store.setState({ frame: 263 }));
    expect(seeks).toHaveLength(1);
    vi.restoreAllMocks();
  });
});

describe("where a seek puts the element", () => {
  // Chromium keeps a seek in whole microseconds rounded down, a frame's start rounded to nearest.
  const landed = (t: number) => Math.floor(t * 1e6);
  const frameStart = (n: number) => Math.round((n / 30) * 1e6);

  it("lands inside the asked frame where its start ends in .67 us (176/30, 179/30), and every other frame", () => {
    expect(landed(176 / 30)).toBeLessThan(frameStart(176)); // the bug: exactly 176/30 shows frame 175
    for (let n = 0; n < 300; n++) {
      expect(landed(seekTime(n / 30))).toBeGreaterThanOrEqual(frameStart(n));
      expect(landed(seekTime(n / 30))).toBeLessThan(frameStart(n + 1));
    }
  });

  it("still reads as there when paused, so a paused standby isn't seeked again", () => {
    expect(shouldSeek(false, false, seekTime(179 / 30), 179 / 30)).toBe(false);
  });
});
