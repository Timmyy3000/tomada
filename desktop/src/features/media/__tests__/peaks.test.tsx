import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import { Waveform } from "../../timeline/Waveform";
import { asyncCache, WORK_TIMEOUT_MS } from "../asyncCache";
import { barHeight, computePeaks, levelAt, peaksCache, peaksKey, peaksTimeoutMs } from "../peaks";
import { POSTER_TIMEOUT_MS } from "../posters";

// Unmount first: a mounted waveform would ask again after the reset and hold the cache's one worker.
afterEach(() => {
  cleanup();
  peaksCache.reset();
});

/** What the fake WebAudio decode returns. */
let decoded: { sampleRate: number; numberOfChannels: number; duration: number; getChannelData: (i: number) => Float32Array } | null = null;
vi.mock("../../../adapter/probe", async (orig) => ({
  ...(await orig<object>()),
  offlineContext: () => ({ decodeAudioData: async () => decoded }),
}));

const asset = (extra: Partial<MediaAsset> = {}): MediaAsset => ({
  id: "m1",
  name: "a.mp4",
  kind: "video",
  duration: 30,
  hasAudio: true,
  url: "blob:a",
  status: "ready",
  addedAt: 0,
  ...extra,
});

describe("peaks", () => {
  it("keeps the lowest and highest sample of each bucket across channels", () => {
    const left = [0, 0.5, -0.2, 0, 0, 0, 0, 0];
    const right = [0, 0, 0, -0.9, 0, 0, 0.1, 0];
    const p = computePeaks([left, right], 8, 2);
    expect(p.rate).toBe(2);
    expect(Array.from(p.max)).toEqual([0.5, expect.closeTo(0.1, 5)]);
    expect(Array.from(p.min)).toEqual([expect.closeTo(-0.9, 5), 0]);
    expect(levelAt(p, 0, 0.5)).toBeCloseTo(0.9, 5);
    expect(levelAt(p, 0.5, 1)).toBeCloseTo(0.1, 5);
    expect(levelAt(p, 5, 6)).toBe(0); // past the end: no bar
  });

  it("scales bars as the square root of linear amplitude: nothing at -60 dBFS or below, full at 0 dBFS", () => {
    expect(barHeight(0)).toBe(0);
    expect(barHeight(0.001)).toBe(0); // -60 dBFS
    expect(barHeight(0.0005)).toBe(0);
    expect(barHeight(1)).toBe(1);
    expect(barHeight(2)).toBe(1);
    expect(barHeight(-0.25)).toBeCloseTo(Math.sqrt(0.249 / 0.999), 12); // sqrt of linear amplitude, either sign
    expect(barHeight(0.1)).toBeCloseTo(Math.sqrt(0.099 / 0.999), 12); // -20 dBFS: about 31 % of the height
  });

  it("only decodes assets that have sound", () => {
    expect(peaksKey(asset())).toBe("blob:a");
    expect(peaksKey(asset({ hasAudio: false }))).toBeNull();
    expect(peaksKey(asset({ kind: "image" }))).toBeNull();
    expect(peaksKey(asset({ status: "missing" }))).toBeNull();
    const { url: _, ...noUrl } = asset();
    expect(peaksKey(noUrl)).toBeNull();
  });

  it("draws nothing until real peaks exist, nor when they can't be read: never a made-up shape", async () => {
    vi.spyOn(globalThis, "fetch").mockRejectedValue(new Error("offline"));
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={300} ppf={10} fps={30} height={44} start={20} />);
    expect(container.querySelector("svg")).toBeNull();
    // Settled before the mock goes, so the cache's one worker is free for the next test.
    await waitFor(() => expect(peaksCache.peek("blob:a")?.state).toBe("failed"));
    expect(container.querySelector("svg")).toBeNull();
    vi.restoreAllMocks();
  });

  it("the 10D envelope follows the real sound: full scale reaches 4 px from the top, silence pinches flat", async () => {
    // One second at full scale, then one second of silence, decoded at 100 Hz.
    const rate = 100;
    const samples = Float32Array.from({ length: 2 * rate }, (_, i) => (i < rate ? (i % 2 ? 1 : -1) : 0));
    decoded = { sampleRate: rate, numberOfChannels: 1, duration: 2, getChannelData: () => samples };
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(new ArrayBuffer(8)));
    // 10 px a frame at 30 fps: 300 px a second.
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={600} ppf={10} fps={30} height={44} start={4} />);
    await waitFor(() => expect(container.querySelector("svg[data-wave=real] path")).not.toBeNull());
    const d = container.querySelector("path")!.getAttribute("d")!;
    const top = [...d.matchAll(/Q([\d.]+) ([\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])] as const).filter(([, y]) => y <= 22);
    expect(top.filter(([x]) => x > 10 && x < 290).every(([, y]) => y === 4)).toBe(true);
    expect(top.filter(([x]) => x > 310).every(([, y]) => y === 22)).toBe(true);
    vi.restoreAllMocks();
  });
});

describe("asyncCache", () => {
  it("waveforms get 10 s plus 1 s a minute, at most 60 s; each key's own limit applies", async () => {
    expect([undefined, 0, 90, 2 * 3600].map(peaksTimeoutMs)).toEqual([60_000, 10_000, 12_000, 60_000]);
    expect(POSTER_TIMEOUT_MS).toBe(15_000);
    vi.useFakeTimers();
    try {
      const c = asyncCache(() => new Promise<number>(() => {}), 2, (k) => (k === "short" ? 1000 : 5000));
      c.get("short");
      c.get("long");
      await vi.advanceTimersByTimeAsync(1010);
      expect(c.peek("short")).toEqual({ state: "failed" });
      expect(c.peek("long")).toEqual({ state: "loading" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives up on work that hangs, so the keys behind it still run", async () => {
    vi.useFakeTimers();
    try {
      const c = asyncCache((k: string) => (k === "hang" ? new Promise<number>(() => {}) : Promise.resolve(k.length)), 1);
      c.get("hang");
      c.get("next");
      await vi.advanceTimersByTimeAsync(WORK_TIMEOUT_MS + 10);
      expect(c.peek("hang")).toEqual({ state: "failed" });
      expect(c.peek("next")).toEqual({ state: "ready", value: 4 });
    } finally {
      vi.useRealTimers();
    }
  });

  it("does each key's work once, a limited number at a time", async () => {
    let running = 0;
    let most = 0;
    const work = vi.fn(async (k: string) => {
      running++;
      most = Math.max(most, running);
      await new Promise((r) => setTimeout(r, 5));
      running--;
      if (k === "bad") throw new Error("no");
      return k.length;
    });
    const c = asyncCache(work, 1);
    expect(c.get("abc").state).toBe("loading");
    c.get("abc");
    c.get("bad");
    await vi.waitFor(() => expect(c.peek("bad")?.state).toBe("failed"));
    expect(c.peek("abc")).toEqual({ state: "ready", value: 3 });
    expect(work).toHaveBeenCalledTimes(2);
    expect(most).toBe(1);
  });
});
