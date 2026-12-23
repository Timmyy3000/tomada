import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import { TILE, Waveform, waveTile } from "../../timeline/Waveform";
import { asyncCache, WORK_TIMEOUT_MS } from "../asyncCache";
import { barHeight, computePeaks, decodeRate, levelAt, PEAK_RATE, peaksCache, peaksKey, peaksTimeoutMs, type Peaks } from "../peaks";
import { POSTER_TIMEOUT_MS } from "../posters";

// Unmount first: a mounted waveform would ask again after the reset and hold the cache's one worker.
afterEach(() => {
  cleanup();
  peaksCache.reset();
});

/** What the fake WebAudio decode returns. */
let decoded: { sampleRate: number; numberOfChannels: number; duration: number; getChannelData: (i: number) => Float32Array } | null = null;
/** The decode context, made at the rate it is asked for. */
const offlineContext = vi.hoisted(() => vi.fn((_rate?: number) => ({ decodeAudioData: async () => decoded })));
vi.mock("../../../adapter/probe", async (orig) => ({ ...(await orig<object>()), offlineContext }));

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
  it("keeps the loudest sample of each bucket across channels, either sign, to 16 bits", () => {
    const left = [0, 0.5, -0.2, 0, 0, 0, 0, 0];
    const right = [0, 0, 0, -0.9, 0, 0, 0.1, 0];
    const p = computePeaks([left, right], 8, 2);
    expect(p.rate).toBe(2);
    expect(Array.from(p.peak)).toEqual([Math.round(0.9 * 32767), Math.round(0.1 * 32767)]);
    expect(levelAt(p, 0, 0.5)).toBeCloseTo(0.9, 4);
    expect(levelAt(p, 0.5, 1)).toBeCloseTo(0.1, 4);
    expect(levelAt(p, 5, 6)).toBe(0); // past the end: no bar
    // A sample just over the -60 dBFS floor survives the rounding.
    expect(barHeight(levelAt(computePeaks([[0.0012]], 8, 8), 0, 1))).toBeGreaterThan(0);
  });

  it("keeps 1 ms peaks from the 8 kHz decode: a 10 ms gap between words still reads as silence", () => {
    expect(PEAK_RATE).toBe(1000);
    // 100 ms of a word, 10 ms of silence, 100 ms of the next word.
    const samples = Float32Array.from({ length: 1680 }, (_, i) => (i >= 800 && i < 880 ? 0 : 0.5));
    const p = computePeaks([samples], 8000);
    expect(p.rate).toBe(1000);
    expect(p.peak.length).toBe(210);
    expect(levelAt(p, 0.101, 0.109)).toBe(0);
    expect(levelAt(p, 0.09, 0.1)).toBeCloseTo(0.5, 4);
  });

  it("decodes at 16 kHz up to 10 minutes, 8 kHz above that or when the length is unknown", async () => {
    expect(decodeRate(600)).toBe(16000);
    expect(decodeRate(600.1)).toBe(8000);
    expect(decodeRate(undefined)).toBe(8000);
    // The rate the decode context is actually made at, from the clip's length in frames at 30 fps.
    decoded = { sampleRate: 8000, numberOfChannels: 1, duration: 1, getChannelData: () => new Float32Array(8000) };
    vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(new ArrayBuffer(8)));
    offlineContext.mockClear();
    render(<Waveform asset={asset({ url: "blob:short", duration: 30 })} sourceIn={0} width={100} ppf={1} fps={30} height={36} top={2} />);
    await waitFor(() => expect(offlineContext.mock.calls).toEqual([[16000]]));
    render(<Waveform asset={asset({ url: "blob:long", duration: 20000 })} sourceIn={0} width={100} ppf={1} fps={30} height={36} top={2} />);
    await waitFor(() => expect(offlineContext.mock.calls).toEqual([[16000], [8000]]));
    await waitFor(() => expect(peaksCache.peek("blob:long")?.state).toBe("ready"));
    vi.restoreAllMocks();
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
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={300} ppf={10} fps={30} height={44} top={16} />);
    expect(container.querySelector("svg")).toBeNull();
    // Settled before the mock goes, so the cache's one worker is free for the next test.
    await waitFor(() => expect(peaksCache.peek("blob:a")?.state).toBe("failed"));
    expect(container.querySelector("svg")).toBeNull();
    vi.restoreAllMocks();
  });

  it("the bars follow the real sound edge to edge: full scale fills its band from the first one, silence is a line of dots", async () => {
    // One second at full scale, then one second of silence, decoded at 1000 Hz.
    const rate = 1000;
    const samples = Float32Array.from({ length: 2 * rate }, (_, i) => (i < rate ? (i % 2 ? 1 : -1) : 0));
    decoded = { sampleRate: rate, numberOfChannels: 1, duration: 2, getChannelData: () => samples };
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(new ArrayBuffer(8)));
    // 10 px a frame at 30 fps: 300 px a second. The band runs from 16 to 41, its middle at 28.5.
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={600} ppf={10} fps={30} height={44} top={16} />);
    await waitFor(() => expect(container.querySelector("svg[data-wave=real] path")).not.toBeNull());
    const top = points(container);
    // Sound that starts at the cut shows at the cut: no forced zero, no side gap.
    expect(top[0]).toEqual([1.5, 17]);
    expect(top.at(-1)).toEqual([598.5, 27.7]);
    expect(top.filter(([x]) => x < 299).every(([, y]) => y === 17)).toBe(true);
    expect(top.filter(([x]) => x > 301).every(([, y]) => y === 27.7)).toBe(true);
    vi.restoreAllMocks();
  });

  it("draws a bar every 3 px, so the gap between two words stays open at 40 px a second", async () => {
    // Two words of 300 ms with a 150 ms gap (6 px at 40 px/s), from the 8 kHz decode.
    const rate = 8000;
    const samples = Float32Array.from({ length: 0.75 * rate }, (_, i) => (i < 0.3 * rate || i >= 0.45 * rate ? 0.5 : 0));
    decoded = { sampleRate: rate, numberOfChannels: 1, duration: 0.75, getChannelData: () => samples };
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(new ArrayBuffer(8)));
    // 40 px a second at 25 fps: 1.6 px a frame.
    const { container } = render(<Waveform asset={asset()} sourceIn={0} width={30} ppf={1.6} fps={25} height={36} top={2} />);
    await waitFor(() => expect(container.querySelector("svg[data-wave=real] path")).not.toBeNull());
    const top = points(container);
    expect(top.map(([x]) => x)).toEqual(Array.from({ length: 10 }, (_, i) => 1.5 + 3 * i));
    // The bars at 13.5 and 16.5 (300 to 450 ms) are the gap: dots, with the words tall on either side.
    const y = new Map(top);
    expect([y.get(13.5), y.get(16.5)]).toEqual([16.7, 16.7]);
    expect(y.get(10.5)).toBeLessThan(10);
    expect(y.get(19.5)).toBeLessThan(10);
    vi.restoreAllMocks();
  });

  it("works each tile out once per zoom, and draws only the part in view", async () => {
    const p: Peaks = { rate: 1000, peak: new Int16Array(60_000).fill(16384) };
    expect(waveTile(p, 40, 3)).toBe(waveTile(p, 40, 3));
    expect(waveTile(p, 80, 3)).not.toBe(waveTile(p, 40, 3));
    expect(waveTile(p, 40, 3)).toHaveLength(TILE);

    const rate = 8000;
    const samples = new Float32Array(60 * rate).fill(0.5);
    decoded = { sampleRate: rate, numberOfChannels: 1, duration: 60, getChannelData: () => samples };
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(new ArrayBuffer(8)));
    // A 60 s clip at 100 px/s (6000 px) of which part is in view.
    const wave = (from: number, to: number) => <Waveform asset={asset()} sourceIn={0} from={from} to={to} width={6000} ppf={4} fps={25} height={36} top={2} />;
    const { container, rerender } = render(wave(0, 1200));
    await waitFor(() => expect(container.querySelector("svg[data-wave=real] path")).not.toBeNull());
    const xs = () => points(container).map(([x]) => x);
    expect([Math.min(...xs()), Math.max(...xs())]).toEqual([1.5, 1198.5]);
    rerender(wave(2600, 4200));
    expect(Math.min(...xs()) - 2600).toBeLessThan(3);
    expect(4200 - Math.max(...xs())).toBeLessThan(3);
    vi.restoreAllMocks();
  });
});

/** The top of each bar. */
const points = (container: HTMLElement) =>
  [...container.querySelector("path")!.getAttribute("d")!.matchAll(/M(-?[\d.]+) (-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])] as [number, number]);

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

it("levelAt finds the loudest however wide it looks, as a look at every bucket would", () => {
  let seed = 7;
  const peak = Int16Array.from({ length: 5000 }, () => (seed = (seed * 16807) % 2147483647) % 32768);
  const p: Peaks = { rate: 1000, peak, start: 0.25 };
  for (let n = 0; n < 400; n++) {
    const from = ((n * 37) % 5300) / 1000;
    const to = from + ((n * 91) % 1500) / 1000;
    let most = 0;
    const [a, b] = [Math.max(0, Math.floor((from - 0.25) * 1000)), Math.ceil((to - 0.25) * 1000)];
    if (to > 0.25) for (let i = a; i < Math.min(5000, Math.max(a + 1, b)); i++) most = Math.max(most, peak[i]!);
    expect(levelAt(p, from, to)).toBe(most / 32767);
  }
});
