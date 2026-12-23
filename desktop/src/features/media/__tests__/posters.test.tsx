import { act, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import { ClipThumb } from "../../timeline/ClipThumb";
import { posterCache, posterKey, posterTime, posterUrl } from "../posters";

afterEach(() => {
  posterCache.reset();
  vi.restoreAllMocks();
});

const video = (extra: Partial<MediaAsset> = {}): MediaAsset => ({
  id: "m1",
  name: "clip.mp4",
  kind: "video",
  duration: 300,
  hasAudio: false,
  url: "blob:clip",
  status: "ready",
  addedAt: 0,
  ...extra,
});

function catchVideos() {
  const made: HTMLVideoElement[] = [];
  const real = document.createElement.bind(document);
  vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
    const el = real(tag);
    if (tag === "video") made.push(el as HTMLVideoElement);
    return el;
  });
  return made;
}

describe("posters", () => {
  it("takes the frame 10% in, at most 1 s", () => {
    expect(posterTime(4)).toBeCloseTo(0.4);
    expect(posterTime(19)).toBe(1);
    expect(posterTime(Number.NaN)).toBe(0);
  });

  it("draws posters for imported videos only", () => {
    expect(posterKey(video())).toBe("blob:clip");
    // An image is drawn small too, from a key that says what it is.
    expect(posterKey(video({ kind: "image" }))).toBe("image:blob:clip");
    expect(posterKey(video({ thumbnailUrl: "/demo/a.jpg" }))).toBeNull();
    expect(posterKey(video({ kind: "audio" }))).toBeNull();
    expect(posterKey(video({ status: "missing" }))).toBeNull();
    expect(posterUrl(video({ thumbnailUrl: "/demo/a.jpg" }))).toBe("/demo/a.jpg");
    expect(posterUrl(video({ kind: "audio" }))).toBeUndefined();
  });

  it("shows a placeholder while drawing, then a no-preview icon if the file can't be decoded", async () => {
    vi.useFakeTimers();
    const made = catchVideos();
    const { container } = render(<ClipThumb asset={video()} />);
    const tile = () => container.querySelector("[data-state]");
    expect(tile()?.getAttribute("data-state")).toBe("loading");
    await act(async () => vi.runOnlyPendingTimers());
    expect(made).toHaveLength(1);
    expect(made[0]!.getAttribute("src")).toBe("blob:clip");
    await act(async () => made[0]!.onerror!(new Event("error")));
    expect(tile()?.getAttribute("data-state")).toBe("failed");
    expect(tile()?.getAttribute("title")).toBe("No preview");
    expect(tile()?.querySelector("svg")).not.toBeNull();
    vi.useRealTimers();
  });

  it("uses a bundled thumbnail as is", () => {
    const { container } = render(<ClipThumb asset={video({ thumbnailUrl: "/demo/a.jpg" })} />);
    expect(container.querySelector("img")?.getAttribute("src")).toBe("/demo/a.jpg");
  });
});
