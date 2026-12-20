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

  it("asks a failure again after retryAfterMs or on retry, never a value (a moved file put back)", async () => {
    let back = false;
    const work = vi.fn(async (k: string) => {
      if (!back) throw new Error("gone");
      return k;
    });
    const now = vi.spyOn(Date, "now").mockReturnValue(1_000);
    const timed = asyncCache(work, 1, undefined, 10_000);
    expect(await timed.load("a")).toMatchObject({ state: "failed" });
    back = true;
    expect(timed.get("a")).toMatchObject({ state: "failed" }); // remembered for now
    now.mockReturnValue(11_000);
    expect(await timed.load("a")).toEqual({ state: "ready", value: "a" });
    now.mockReturnValue(99_000);
    expect(await timed.load("a")).toEqual({ state: "ready", value: "a" });
    expect(work).toHaveBeenCalledTimes(2);

    // A file that never works: each failure in a row doubles the wait (10 s, 20 s, 40 s), so it isn't redone every 10 s.
    back = false;
    now.mockReturnValue(0);
    expect(await timed.load("c")).toMatchObject({ state: "failed" }); // 1st failure at 0
    now.mockReturnValue(10_000);
    expect(await timed.load("c")).toMatchObject({ state: "failed" }); // 2nd at 10 s
    now.mockReturnValue(29_999);
    expect(timed.get("c")).toMatchObject({ state: "failed" }); // waits 20 s now
    now.mockReturnValue(30_000);
    expect(await timed.load("c")).toMatchObject({ state: "failed" }); // 3rd at 30 s
    now.mockReturnValue(69_999);
    expect(timed.get("c")).toMatchObject({ state: "failed" }); // then 40 s
    expect(work.mock.calls.filter(([k]) => k === "c")).toHaveLength(3);
    back = true;
    timed.retry("c"); // a moved file put back: at once, and the count starts over
    expect(await timed.load("c")).toEqual({ state: "ready", value: "c" });

    back = false;
    const manual = asyncCache(work, 1);
    expect(await manual.load("b")).toMatchObject({ state: "failed" });
    back = true;
    now.mockReturnValue(1e9);
    expect(manual.get("b")).toMatchObject({ state: "failed" }); // no timed retry without the option
    manual.retry("b");
    expect(await manual.load("b")).toEqual({ state: "ready", value: "b" });
    now.mockRestore();
  });
});
