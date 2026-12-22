import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { errorVerdict, forgetUnplayable, mediaStackVersion, reloadUnplayable, reportUnplayable, unplayableOf } from "../../../adapter/playability";
import type { MediaAsset } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { UnplayableMark } from "../../media/UnplayableMark";
import { pictureAt } from "../playback";
import { Viewer } from "../Viewer";
import { posterCache } from "../../media/posters";
import { peaksCache } from "../../media/peaks";

afterEach(() => {
  forgetUnplayable();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** The one-byte Range read that tells "can't open" from "can't decode" on error code 4. */
const fileReadable = (ok: boolean) =>
  vi.spyOn(globalThis, "fetch").mockImplementation(async () => (ok ? new Response("x", { status: 206 }) : Promise.reject(new TypeError("Failed to fetch"))));

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  const p = store.getState().project!;
  const shown = pictureAt(p.sequence, p.media, 0)!.asset;
  return { store, shown, video: document.querySelector("video")! };
}

const overlay = () => screen.queryByText("Can't preview this file here");

describe("a file this computer can't decode is said, never a silent black viewer", () => {
  it("on a media element decode error", async () => {
    const { video, shown } = await setup();
    const read = fileReadable(true);
    Object.defineProperty(video, "error", { configurable: true, value: { code: 4 } });
    fireEvent.error(video);
    expect(await screen.findByText("Can't preview this file here")).toBeInTheDocument();
    expect(read.mock.calls[0]![1]).toMatchObject({ headers: { Range: "bytes=0-0" } });
    expect(screen.getByText(/Convert it to MP4 \(H\.264 video, AAC sound\)/)).toBeInTheDocument();
    expect(screen.getByText(new RegExp(`${shown.name}: This computer can't decode this file`))).toBeInTheDocument();
  });

  it("on a network error it keeps the old message, not a decoding one", async () => {
    const { video } = await setup();
    Object.defineProperty(video, "error", { configurable: true, value: { code: 2 } });
    fireEvent.error(video);
    expect(overlay()).not.toBeInTheDocument();
    expect(screen.getByText(/Demo media isn't generated yet/)).toBeInTheDocument();
  });

  it("code 4 on a missing file is the moved-file case: no decode verdict, nothing remembered", async () => {
    const { store, video, shown } = await setup();
    const read = fileReadable(true);
    const p = store.getState().project!;
    act(() => store.setState({ project: { ...p, media: p.media.map((m) => (m.id === shown.id ? { ...m, status: "missing" as const } : m)) } }));
    Object.defineProperty(video, "error", { configurable: true, value: { code: 4 } });
    fireEvent.error(video);
    await act(async () => {});
    expect(read).not.toHaveBeenCalled();
    expect(overlay()).not.toBeInTheDocument();
    expect(unplayableOf(shown)).toBeNull();
  });

  it("code 4 on a file that can't be read (moved, locked) isn't a decode verdict either", async () => {
    const { video, shown } = await setup();
    fileReadable(false);
    Object.defineProperty(video, "error", { configurable: true, value: { code: 4 } });
    fireEvent.error(video);
    expect(await screen.findByText(/Demo media isn't generated yet/)).toBeInTheDocument();
    expect(overlay()).not.toBeInTheDocument();
    expect(unplayableOf(shown)).toBeNull();
  });

  it("a moved file put back plays again on the next play, and its poster and waveform try again", async () => {
    const { store, video, shown } = await setup();
    const retries = [vi.spyOn(posterCache, "retry"), vi.spyOn(peaksCache, "retry")];
    fileReadable(false);
    Object.defineProperty(video, "error", { configurable: true, value: { code: 4 } });
    fireEvent.error(video);
    expect(await screen.findByText(/Demo media isn't generated yet/)).toBeInTheDocument();
    // Put back: the next play forgets the failure and reloads the element.
    const load = vi.spyOn(video, "load").mockImplementation(() => {});
    act(() => store.getState().setPlaying(true));
    expect(load).toHaveBeenCalled();
    expect(screen.queryByText(/Demo media isn't generated yet/)).not.toBeInTheDocument();
    Object.defineProperty(video, "error", { configurable: true, value: null });
    fireEvent.loadedData(video);
    for (const r of retries) expect(r).toHaveBeenCalledWith(shown.url);
  });

  it("a file that plays doesn't redo its failed waveform at every cut onto it (too long, can't decode)", async () => {
    const { video } = await setup();
    const retries = [vi.spyOn(posterCache, "retry"), vi.spyOn(peaksCache, "retry")];
    fireEvent.loadedData(video);
    fireEvent.loadedData(video);
    for (const r of retries) expect(r).not.toHaveBeenCalled();
  });

  it("when metadata loads with no picture size", async () => {
    const { video } = await setup();
    fireEvent.loadedMetadata(video); // jsdom: videoWidth 0
    expect(overlay()).toBeInTheDocument();
    expect(screen.getByText(/Its video can't be decoded/)).toBeInTheDocument();
  });

  it("when playback runs but the picture decodes nothing (black)", async () => {
    vi.useFakeTimers();
    const { store, video } = await setup();
    Object.defineProperty(video, "paused", { configurable: true, get: () => false });
    Object.defineProperty(video, "webkitVideoDecodedByteCount", { configurable: true, value: 0 });
    Object.defineProperty(video, "webkitAudioDecodedByteCount", { configurable: true, value: 500 });
    let t = 0;
    Object.defineProperty(video, "currentTime", { configurable: true, get: () => t, set: () => {} });
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(overlay()).toBeInTheDocument();
    expect(screen.getByText(/the picture stays black/)).toBeInTheDocument();
  });

  it("when playback never advances", async () => {
    vi.useFakeTimers();
    const { store, video } = await setup();
    Object.defineProperty(video, "paused", { configurable: true, get: () => false });
    act(() => store.getState().setPlaying(true));
    await act(async () => vi.advanceTimersByTime(4000));
    expect(screen.getByText(/doesn't play on this computer/)).toBeInTheDocument();
  });

  it("keeps a sound-only problem as a strip, with the picture still shown", async () => {
    const { store } = await setup();
    const p = store.getState().project!;
    const music = p.media.find((m) => m.kind === "audio")!;
    act(() => store.getState().seek(p.sequence.clips.find((c) => c.assetId === music.id)!.start));
    act(() => reportUnplayable(music, errorVerdict(4, "sound")!));
    expect(overlay()).not.toBeInTheDocument();
    expect(screen.getByText(/No sound in preview/)).toBeInTheDocument();
  });

  it("remembers the finding, so it shows before playing next time", async () => {
    const first = await setup();
    reportUnplayable(first.shown, errorVerdict(4, "picture")!);
    document.body.innerHTML = "";
    await setup();
    expect(overlay()).toBeInTheDocument();
  });

  it("forgets findings from another WebView2 or Chromium version: an update can add a decoder", () => {
    const asset: MediaAsset = { id: "a".repeat(64), name: "e.mov", kind: "video", duration: 9, hasAudio: true, status: "ready", addedAt: 0 };
    reportUnplayable(asset, errorVerdict(4, "picture")!);
    reloadUnplayable();
    expect(unplayableOf(asset)).not.toBeNull(); // same version: still known next session
    const saved = JSON.parse(localStorage.getItem("tomada.unplayable.v2")!) as { stack: string };
    expect(saved.stack).toBe(mediaStackVersion());
    localStorage.setItem("tomada.unplayable.v2", JSON.stringify({ ...saved, stack: "Chrome/1.0.0.0" }));
    reloadUnplayable();
    expect(unplayableOf(asset)).toBeNull();
  });

  it("clears a remembered finding once the file plays: the clock runs and a sized picture decodes", async () => {
    vi.useFakeTimers();
    const { store, video, shown } = await setup();
    act(() => reportUnplayable(shown, errorVerdict(3, "picture")!));
    expect(overlay()).toBeInTheDocument();
    Object.defineProperty(video, "paused", { configurable: true, get: () => false });
    Object.defineProperty(video, "videoWidth", { configurable: true, value: 1920 });
    Object.defineProperty(video, "webkitVideoDecodedByteCount", { configurable: true, value: 9000 });
    Object.defineProperty(video, "webkitAudioDecodedByteCount", { configurable: true, value: 500 });
    let t = 0;
    Object.defineProperty(video, "currentTime", { configurable: true, get: () => t, set: () => {} });
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(overlay()).not.toBeInTheDocument();
    expect(unplayableOf(shown)).toBeNull();
  });

  it("a source file previewed on its own clears a sound finding once its sound decodes: it is the only watcher of it", async () => {
    vi.useFakeTimers();
    const { store, video } = await setup();
    act(() => store.getState().previewSource("m-interview"));
    const shown = store.getState().project!.media.find((m) => m.id === "m-interview")!;
    expect(shown.hasAudio).toBe(true);
    act(() => reportUnplayable(shown, { part: "sound", reason: "r", fix: "f" }));
    Object.defineProperty(video, "paused", { configurable: true, get: () => false });
    Object.defineProperty(video, "videoWidth", { configurable: true, value: 1920 });
    Object.defineProperty(video, "webkitVideoDecodedByteCount", { configurable: true, value: 9000 });
    Object.defineProperty(video, "webkitAudioDecodedByteCount", { configurable: true, value: 500 });
    let t = 0;
    Object.defineProperty(video, "currentTime", { configurable: true, get: () => t, set: () => {} });
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(video.muted).toBe(false); // it carries the sound
    expect(unplayableOf(shown)).toBeNull();
  });

  it("a picture that doesn't carry the sound leaves a sound finding to the element that plays it", async () => {
    // On the timeline a picture never plays sound: its sound clips do, in sound elements. Its own track muted and
    // a slipped clip of the same file on A3: that element's sound finding must survive the picture playing clean
    // with decoded audio, or the strip flaps.
    vi.useFakeTimers();
    const { store, video, shown } = await setup();
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        const a3 = { id: "t-a3", ref: "A3", role: "effects" as const, initialRole: "effects" as const, hidden: false, muted: false, locked: false, soloed: false, color: null };
        const slipped = { id: "c-slip", trackId: "t-a3", assetId: shown.id, start: 0, sourceIn: 90, duration: 300 };
        const tracks = [...seq.tracks.map((t) => (t.id === "t-a1" ? { ...t, muted: true } : t)), a3];
        return { project: { ...s.project!, sequence: { ...seq, tracks, clips: [...seq.clips, slipped] } } };
      }),
    );
    act(() => reportUnplayable(shown, { part: "sound", reason: "r", fix: "f" }));
    Object.defineProperty(video, "paused", { configurable: true, get: () => false });
    Object.defineProperty(video, "videoWidth", { configurable: true, value: 1920 });
    Object.defineProperty(video, "webkitVideoDecodedByteCount", { configurable: true, value: 9000 });
    Object.defineProperty(video, "webkitAudioDecodedByteCount", { configurable: true, value: 500 });
    let t = 0;
    Object.defineProperty(video, "currentTime", { configurable: true, get: () => t, set: () => {} });
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(video.muted).toBe(true); // it doesn't carry the sound
    expect(unplayableOf(shown)?.part).toBe("sound");
  });

  it("clean sound from another clip of the same file keeps its picture finding", async () => {
    // HEVC picture that doesn't decode, its sound on a second, slipped clip: the <audio> playing
    // that sound cleanly must not wipe the picture finding, or the overlay flaps.
    vi.useFakeTimers();
    const { store, shown } = await setup();
    act(() =>
      store.setState((s) => {
        const seq = s.project!.sequence;
        const a3 = { id: "t-a3", ref: "A3", role: "effects" as const, initialRole: "effects" as const, hidden: false, muted: false, locked: false, soloed: false, color: null };
        const slipped = { id: "c-slip", trackId: "t-a3", assetId: shown.id, start: 0, sourceIn: 90, duration: 300 };
        return { project: { ...s.project!, sequence: { ...seq, tracks: [...seq.tracks, a3], clips: [...seq.clips, slipped] } } };
      }),
    );
    act(() => reportUnplayable(shown, { part: "picture", reason: "Its video doesn't decode on this computer: the picture stays black.", fix: "f" }));
    expect(overlay()).toBeInTheDocument();
    const audio = [...document.querySelectorAll("audio")].find((a) => a.getAttribute("src") === shown.url)!;
    expect(audio).toBeDefined();
    let t = 0;
    Object.defineProperty(audio, "paused", { configurable: true, get: () => false });
    Object.defineProperty(audio, "webkitAudioDecodedByteCount", { configurable: true, value: 500 });
    Object.defineProperty(audio, "currentTime", { configurable: true, get: () => t, set: () => {} });
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(unplayableOf(shown)?.part).toBe("picture");
    expect(overlay()).toBeInTheDocument();
    // A sound finding on that file is what the sound element may clear.
    forgetUnplayable();
    act(() => reportUnplayable(shown, { part: "sound", reason: "r", fix: "f" }));
    act(() => store.getState().setPlaying(false));
    act(() => store.getState().setPlaying(true));
    for (let i = 0; i < 8; i++) {
      t += 0.5;
      await act(async () => vi.advanceTimersByTime(500));
    }
    expect(unplayableOf(shown)).toBeNull();
  });

  it("marks the clip and Media item, with the reason as the tooltip", () => {
    const asset: MediaAsset = { id: "m9", name: "e.mkv", kind: "video", duration: 9, hasAudio: true, status: "ready", addedAt: 0 };
    const { container, rerender } = render(<UnplayableMark asset={asset} />);
    expect(container.firstChild).toBeNull();
    act(() => reportUnplayable(asset, errorVerdict(4, "picture")!));
    rerender(<UnplayableMark asset={asset} />);
    const mark = container.querySelector("[data-unplayable]")!;
    expect(mark.getAttribute("title")).toMatch(/^Can't preview here\. This computer can't decode this file\. Convert it to MP4/);
  });
});

it("says why a file on another computer isn't shown, paused and playing, and holds no other picture under it", async () => {
  const { store, shown } = await setup();
  const why = "Not available: \\\\server\\share\\b.mp4 isn't on this computer's own disks.";
  const p = store.getState().project!;
  const { url: _, ...rest } = shown;
  const far: MediaAsset = { ...rest, id: "far", name: "b.mp4", status: "noPreview", statusDetail: why, blocked: true };
  const first = p.sequence.clips.find((c) => c.assetId === shown.id)!;
  // Half a second of a file that plays, then one that is never looked at.
  const clips = [{ ...first, start: 0, duration: 15 }, { ...first, id: "far-clip", assetId: "far", start: 15, duration: 60 }].map(({ linkId: _l, ...c }) => c);
  act(() => store.setState({ project: { ...p, media: [shown, far], sequence: { ...p.sequence, clips } }, frame: 14, playing: true }));
  const video = document.querySelector<HTMLVideoElement>(`video[data-layer="${first.id}"]`)!;
  Object.defineProperty(video, "readyState", { configurable: true, value: 4 });
  fireEvent.loadedData(video);
  expect(screen.queryByText(/Not available/)).toBeNull();
  act(() => store.setState({ frame: 16 }));
  expect(screen.getByText(`Can't play b.mp4. ${why}`)).toBeInTheDocument();
  expect(document.querySelector("video[data-held]")).toBeNull();
  act(() => store.setState({ playing: false, frame: 20 }));
  expect(screen.getByText(`Can't play b.mp4. ${why}`)).toBeInTheDocument();
});
