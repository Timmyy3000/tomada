import { act, render, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../Viewer";
import { needsBlob, releaseAllPlayable, usePlayableUrl } from "../playableUrl";

/** A fetch response whose body is a jsdom Blob (Node's Response can't read one). */
const okBlob = () => ({ ok: true, status: 200, blob: async () => new Blob(["x"]) }) as unknown as Response;

const g = globalThis as { __TAURI_INTERNALS__?: unknown };

afterEach(() => {
  delete g.__TAURI_INTERNALS__;
  releaseAllPlayable();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("usePlayableUrl (packaged app serves bundled files without Range)", () => {
  beforeEach(() => {
    g.__TAURI_INTERNALS__ = {};
  });

  it("leaves URLs alone outside the packaged app and for non-demo or non-media files", () => {
    delete g.__TAURI_INTERNALS__;
    expect(needsBlob("/demo/interview.mp4")).toBe(false);
    g.__TAURI_INTERNALS__ = {};
    expect(needsBlob("/demo/interview.mp4")).toBe(true);
    expect(needsBlob("/demo/music.m4a")).toBe(true);
    expect(needsBlob("/demo/product.jpg")).toBe(false);
    expect(needsBlob("http://asset.localhost/C%3A/media/a.mp4")).toBe(false);
    expect(needsBlob(undefined)).toBe(false);
  });

  it("plays bundled demo media from a Blob URL, fetched once and shared", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockResolvedValue(okBlob());
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:demo-1");
    const a = renderHook(() => usePlayableUrl("/demo/interview.mp4"));
    const b = renderHook(() => usePlayableUrl("/demo/interview.mp4"));
    // Nothing to play until the Blob is ready: an unseekable source would start at 0.
    expect(a.result.current).toBeUndefined();
    await waitFor(() => expect(a.result.current).toBe("blob:demo-1"));
    await waitFor(() => expect(b.result.current).toBe("blob:demo-1"));
    expect(fetchSpy).toHaveBeenCalledTimes(1);
    expect(create).toHaveBeenCalledTimes(1);
  });

  it("revokes the object URL a while after its last user goes, not at once", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValue(okBlob());
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:demo-2");
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const view = renderHook(() => usePlayableUrl("/demo/beach.mp4"));
    await waitFor(() => expect(view.result.current).toBe("blob:demo-2"));
    vi.useFakeTimers();
    view.unmount();
    expect(revoke).not.toHaveBeenCalled();
    vi.advanceTimersByTime(30_000);
    expect(revoke).toHaveBeenCalledWith("blob:demo-2");
  });

  it("never hands back a revoked object URL when a clip returns after the release delay", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValue(okBlob());
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValueOnce("blob:first").mockReturnValueOnce("blob:second");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const view = renderHook(({ url }: { url: string | undefined }) => usePlayableUrl(url), { initialProps: { url: "/demo/interview.mp4" as string | undefined } });
    await waitFor(() => expect(view.result.current).toBe("blob:first"));
    // The playhead leaves for a gap or a still, for longer than the release delay.
    vi.useFakeTimers();
    view.rerender({ url: undefined });
    vi.advanceTimersByTime(30_000);
    vi.useRealTimers();
    view.rerender({ url: "/demo/interview.mp4" });
    expect(view.result.current).toBeUndefined();
    await waitFor(() => expect(view.result.current).toBe("blob:second"));
    expect(create).toHaveBeenCalledTimes(2);
  });

  it("falls back to the plain URL when the fetch fails, so the usual error shows", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response("", { status: 404 }));
    const view = renderHook(() => usePlayableUrl("/demo/harbor.mp4"));
    await waitFor(() => expect(view.result.current).toBe("/demo/harbor.mp4"));
  });
});

describe("Viewer seeking", () => {
  beforeEach(() => {
    vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  });

  async function setup() {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    const video = document.querySelector("video")!;
    // A decodable file: metadata brings a picture size (jsdom's is 0, which reads as undecodable).
    Object.defineProperty(video, "videoWidth", { configurable: true, value: 1280 });
    Object.defineProperty(video, "videoHeight", { configurable: true, value: 720 });
    return { store, video };
  }

  /** Track writes to currentTime on one element; reads return the last write. */
  function trackTime(el: HTMLMediaElement) {
    const writes: number[] = [];
    let now = 0;
    Object.defineProperty(el, "currentTime", {
      configurable: true,
      get: () => now,
      set: (v: number) => {
        writes.push(v);
        now = v;
      },
    });
    return { writes, reset: (v: number) => (now = v) };
  }

  it("seeks to the playhead once when metadata arrives, even while paused", async () => {
    const { store } = await setup();
    // 0:15 is three seconds into product.mp4 on V2, an inset over the interview in its own element.
    act(() => store.getState().seek(15 * 30));
    const video = [...document.querySelectorAll("video")].find((v) => v.getAttribute("src")?.includes("product"))!;
    Object.defineProperty(video, "videoWidth", { configurable: true, value: 1280 });
    Object.defineProperty(video, "videoHeight", { configurable: true, value: 720 });
    const time = trackTime(video);
    // The element dropped the earlier seek (still loading) and sits at 0.
    time.reset(0);
    act(() => {
      video.dispatchEvent(new Event("loadedmetadata"));
    });
    expect(time.writes).toHaveLength(1);
    expect(time.writes[0]).toBeCloseTo(3, 1);
    // Another metadata event at the right place does not seek again.
    act(() => {
      video.dispatchEvent(new Event("loadedmetadata"));
    });
    expect(time.writes).toHaveLength(1);
  });

  it("does not keep seeking a loaded element that has nothing seekable", async () => {
    const { store, video } = await setup();
    Object.defineProperty(video, "readyState", { configurable: true, get: () => 4 });
    Object.defineProperty(video, "seekable", { configurable: true, get: () => ({ length: 0 }) });
    const time = trackTime(video);
    for (const s of [5, 6, 7, 8]) act(() => store.getState().seek(s * 30));
    expect(time.writes).toHaveLength(0);
  });
});
