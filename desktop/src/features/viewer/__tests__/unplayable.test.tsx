import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { forgetUnplayable, reportUnplayable, errorVerdict } from "../../../adapter/playability";
import type { MediaAsset } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { UnplayableMark } from "../../media/UnplayableMark";
import { pictureAt } from "../playback";
import { Viewer } from "../Viewer";

afterEach(() => {
  forgetUnplayable();
  vi.useRealTimers();
});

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
    Object.defineProperty(video, "error", { configurable: true, value: { code: 4 } });
    fireEvent.error(video);
    expect(overlay()).toBeInTheDocument();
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
