import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { isCut, pictureAt, shouldSeek, soundAt, sourceRange } from "../playback";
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
    expect(screen.getByRole("button", { name: "Expand viewer" })).toHaveAttribute("aria-pressed", "true");
  });

  it("marks in and out on Source, adds the range at the playhead and returns to the timeline", async () => {
    const store = await setup();
    act(() => {
      store.getState().seek(12 * FPS);
      store.getState().previewSource("m-harbor");
    });
    expect(screen.getByText("Source")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Back to timeline · 0:12/ })).toBeInTheDocument();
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

  it("Back to timeline restores the timeline frame and inserts nothing", async () => {
    const store = await setup();
    act(() => {
      store.getState().seek(5 * FPS);
      store.getState().previewSource("m-beach");
      store.getState().seek(3 * FPS);
    });
    const before = store.getState().project!.sequence.clips.length;
    fireEvent.click(screen.getByRole("button", { name: /Back to timeline/ }));
    expect(store.getState()).toMatchObject({ playTarget: "timeline", frame: 5 * FPS });
    expect(store.getState().project!.sequence.clips).toHaveLength(before);
  });

  it("shows the demo media hint when a file fails to load", async () => {
    await setup();
    const video = document.querySelector("video")!;
    fireEvent.error(video);
    expect(screen.getByText("Demo media isn't generated yet. Run bun run fixtures:media.")).toBeInTheDocument();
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
    expect(soundAt(hidden, p.media, 13 * FPS, under).pictureAudible).toBe(true);
    const muted = { ...hidden, tracks: hidden.tracks.map((t) => (t.ref === "A1" ? { ...t, muted: true } : t)) };
    expect(soundAt(muted, p.media, 13 * FPS, under).pictureAudible).toBe(false);
    expect(pictureAt({ ...p.sequence, clips: [] }, p.media, 0)).toBeNull();
  });

  it("solo silences other sound tracks; mute wins over solo", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    // Add a music track A2 with a clip under 13 s.
    const music = { id: "t-a2", ref: "A2", role: "music" as const, initialRole: "music" as const, hidden: false, muted: false, locked: false, soloed: false, color: null };
    const clipA2 = { id: "c-music", trackId: "t-a2", assetId: "m-interview", start: 0, sourceIn: 0, duration: 30 * FPS };
    // V2 hidden so the interview picture (linked to A1) is on top.
    const tracks = p.sequence.tracks.map((t) => (t.ref === "V2" ? { ...t, hidden: true } : t));
    const seq = { ...p.sequence, tracks: [...tracks, music], clips: [...p.sequence.clips, clipA2] };
    const at = 13 * FPS;
    const under = pictureAt(seq, p.media, at)!;
    const base = soundAt(seq, p.media, at, under);
    expect(base.pictureAudible).toBe(true);
    expect(base.extra?.clip.id).toBe("c-music");

    const soloA2 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-a2" ? { ...t, soloed: true } : t)) };
    const s1 = soundAt(soloA2, p.media, at, under);
    expect(s1.pictureAudible).toBe(false);
    expect(s1.extra?.clip.id).toBe("c-music");

    const soloA1 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-a1" ? { ...t, soloed: true } : t)) };
    const s2 = soundAt(soloA1, p.media, at, under);
    expect(s2.pictureAudible).toBe(true);
    expect(s2.extra).toBeNull();

    const soloMuted = { ...soloA1, tracks: soloA1.tracks.map((t) => (t.id === "t-a1" ? { ...t, muted: true } : t)) };
    const s3 = soundAt(soloMuted, p.media, at, under);
    expect(s3.pictureAudible).toBe(false);
    expect(s3.extra).toBeNull();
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
    // While playing, a cut always seeks; otherwise drift under 0.25 s is tolerated.
    expect(shouldSeek(true, true, 13.0, 13.01)).toBe(true);
    expect(shouldSeek(false, true, 10.0, 10.17)).toBe(false);
    expect(shouldSeek(false, false, 10.0, 10.01)).toBe(true);
  });

  async function playAcross(gapFrames: number) {
    vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
    // Elements that load and decode at once, as a warm cache would: each has a frame as soon as asked.
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(4);
    vi.spyOn(HTMLMediaElement.prototype, "seekable", "get").mockReturnValue({ length: 1, start: () => 0, end: () => 1e6 } as TimeRanges);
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
    // Fake clocks on every pooled picture element: reads return the last write.
    const tracked = new Map<HTMLVideoElement, { now: number; seeks: number[] }>();
    for (const v of document.querySelectorAll("video")) {
      const t = { now: 0, seeks: [] as number[] };
      tracked.set(v, t);
      Object.defineProperty(v, "currentTime", {
        configurable: true,
        get: () => t.now,
        set: (x: number) => {
          t.seeks.push(x);
          t.now = x;
        },
      });
    }
    const active = () => document.querySelector<HTMLVideoElement>("video[data-active]")!;
    act(() => store.setState({ playing: true, frame: 261 }));
    const before = active();
    tracked.get(before)!.now = 13.0 - 0.01; // the element has played up to just before the joint
    for (const t of tracked.values()) t.seeks.length = 0;
    act(() => store.setState({ frame: 270 }));
    const after = active();
    const seeksAtCut = [...tracked.values()].flatMap((t) => t.seeks);
    const standbyTime = tracked.get(after)!.now;
    vi.restoreAllMocks();
    return { sameElement: before === after, seeksAtCut, time: standbyTime, playing: !after.paused };
  }

  it("plays straight through a razor joint over contiguous source on the same element", async () => {
    const r = await playAcross(0);
    expect(r.sameElement).toBe(true);
    expect(r.seeksAtCut).toEqual([]);
  });

  it("cuts past a removed stretch shorter than the drift tolerance to a slot already sitting there", async () => {
    const r = await playAcross(3);
    // The standby slot was pre-seeked before the cut, so the cut itself is a swap with no seek.
    expect(r.sameElement).toBe(false);
    expect(r.seeksAtCut).toEqual([]);
    expect(r.time).toBeCloseTo(13.1, 5);
  });

  it("cuts past a single removed frame to a pre-seeked slot", async () => {
    const r = await playAcross(1);
    expect(r.sameElement).toBe(false);
    expect(r.seeksAtCut).toEqual([]);
    expect(r.time).toBeCloseTo(391 / 30, 5);
  });
});
