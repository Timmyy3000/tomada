import { render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import { Waveform } from "../../timeline/Waveform";
import { asyncCache } from "../asyncCache";
import { barHeight, computePeaks, levelAt, peaksCache, peaksKey } from "../peaks";

afterEach(() => peaksCache.reset());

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

  it("scales bars in dB: silence draws nothing, full scale draws full height", () => {
    expect(barHeight(0)).toBe(0);
    expect(barHeight(0.001)).toBe(0); // -60 dB
    expect(barHeight(1)).toBe(1);
    expect(barHeight(10 ** (-24 / 20))).toBeCloseTo(0.5);
  });

  it("only decodes assets that have sound", () => {
    expect(peaksKey(asset())).toBe("blob:a");
    expect(peaksKey(asset({ hasAudio: false }))).toBeNull();
    expect(peaksKey(asset({ kind: "image" }))).toBeNull();
    expect(peaksKey(asset({ status: "missing" }))).toBeNull();
    const { url: _, ...noUrl } = asset();
    expect(peaksKey(noUrl)).toBeNull();
  });

  it("draws no bars until real peaks exist, never a made-up shape", () => {
    vi.spyOn(globalThis, "fetch").mockReturnValue(new Promise(() => {}));
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={300} ppf={10} fps={30} />);
    expect(container.querySelectorAll("line")).toHaveLength(0);
    vi.restoreAllMocks();
  });
});

describe("asyncCache", () => {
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
