import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import { asyncCache } from "../asyncCache";
import { peaksCache } from "../peaks";
import { posterCache } from "../posters";
import { prepareAsset } from "../prepare";

afterEach(() => {
  posterCache.reset();
  peaksCache.reset();
  vi.restoreAllMocks();
});

const asset = (extra: Partial<MediaAsset> = {}): MediaAsset => ({ id: "m1", name: "a.mp4", kind: "video", duration: 30, hasAudio: false, url: "blob:a", status: "ready", addedAt: 0, ...extra });

describe("prepare functions for the import queue", () => {
  it("skip work an asset doesn't need, and never reject", async () => {
    expect(await prepareAsset(asset({ kind: "audio", hasAudio: false }))).toEqual({ poster: "none", peaks: "none", ms: { poster: 0, peaks: 0 } });
    expect(await prepareAsset(asset({ thumbnailUrl: "/demo/a.jpg" }))).toMatchObject({ poster: "none", peaks: "none" });
    vi.spyOn(globalThis, "fetch").mockRejectedValue(new Error("offline"));
    // jsdom can't decode: both fail, and say so instead of throwing.
    const made: HTMLVideoElement[] = [];
    const real = document.createElement.bind(document);
    vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
      const el = real(tag);
      if (tag === "video") made.push(el as HTMLVideoElement);
      return el;
    });
    const pending = prepareAsset(asset({ hasAudio: true }));
    await vi.waitFor(() => expect(made).toHaveLength(1));
    made[0]!.onerror!(new Event("error"));
    expect(await pending).toMatchObject({ poster: "failed", peaks: "failed" });
  });

  it("load settles once per key and never runs cached work again", async () => {
    const work = vi.fn(async (k: string) => k.length);
    const c = asyncCache(work, 2);
    expect(await c.load("abc")).toEqual({ state: "ready", value: 3 });
    expect(await c.load("abc")).toEqual({ state: "ready", value: 3 });
    await Promise.all([c.load("x"), c.load("x")]);
    expect(work).toHaveBeenCalledTimes(2);
  });
});
