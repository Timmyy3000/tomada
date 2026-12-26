import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import type { Peaks } from "../../media/peaks";
import { Waveform } from "../Waveform";

/*
 * Sound at the cut shows at the cut. One second at 1 kHz, full scale only in the first and last frame (30 fps) and
 * silent between, drawn at 25 px/s: the first and last bars stand at the clip's edges at the transient's full height.
 */
const FPS = 30;
const RATE = 1000;
const loud = (i: number) => i < RATE / FPS || i >= RATE - RATE / FPS;
const edges: Peaks = { rate: RATE, peak: Int16Array.from({ length: RATE }, (_, i) => (loud(i) ? 32767 : 0)) };
/** One second, full scale only at these milliseconds. */
const impulses = (...ms: number[]): Peaks => ({ rate: RATE, peak: Int16Array.from({ length: RATE }, (_, i) => (ms.includes(i) ? 32767 : 0)) });
let peaks = edges;
vi.mock("../../media/peaks", async (orig) => ({ ...(await orig<object>()), usePeaks: () => peaks }));

const HEIGHT = 36;
const TOP = 16;
/** Half a bar's height: at full scale, 1 px short of the band (3 px above the clip's foot), and in silence. */
const FULL = (HEIGHT - 3 - TOP) / 2 - 1;
const SILENT = 0.8;

/** Each bar as [x, half its height]. */
const bars = (d: string) => [...d.matchAll(/M(-?[\d.]+) (-?[\d.]+)V(-?[\d.]+)/g)].map((m) => [Number(m[1]), (Number(m[3]) - Number(m[2])) / 2] as [number, number]);
function top(sourceIn: number, width: number): [number, number][] {
  const { container } = render(<Waveform asset={{} as MediaAsset} sourceIn={sourceIn} width={width} ppf={25 / FPS} fps={FPS} height={HEIGHT} top={TOP} />);
  return bars(container.querySelector("path")!.getAttribute("d")!);
}
const near = (x: number, edge: number) => expect(Math.abs(x - edge)).toBeLessThan(3);
const loudAt = (bar: [number, number] | undefined, edge: number) => {
  near(bar![0], edge);
  expect(bar![1]).toBeCloseTo(FULL, 1);
};

describe("the waveform of a clip that changes its speed", () => {
  it("shows a sound where it is heard: later in the film after a slow part, and wider in it", () => {
    // As filmed for 10 frames, over to half speed by frame 20, where 17.5 of the file have gone, and so to the end.
    const way = { id: "s", trackId: "A1", assetId: "m", start: 0, sourceIn: 0, duration: 50, ramps: [{ at: 10, duration: 10, to: 0.5, from: 10 }] };
    const draw = (ms: number[]) => {
      peaks = impulses(...ms);
      const { container } = render(<Waveform asset={{} as MediaAsset} sourceIn={0} way={way} width={500} ppf={10} fps={FPS} height={HEIGHT} top={TOP} />);
      peaks = edges;
      return bars(container.querySelector("path")!.getAttribute("d")!).filter(([, h]) => h > SILENT + 0.1).map(([x]) => x);
    };
    // Frame 5 of the file before the ramp, and frame 25 after it: 20 + (25 - 17.5) / 0.5 = 35 frames into the clip.
    const [before, after] = [draw([Math.round((5 / FPS) * RATE)]), draw([Math.round((25 / FPS) * RATE)])];
    for (const x of before) expect(Math.abs(x - 50)).toBeLessThan(6);
    for (const x of after) expect(Math.abs(x - 350)).toBeLessThan(6);
    expect([before.length > 0, after.length > 0]).toEqual([true, true]);
  });
});

describe("waveform edges", () => {
  it("a transient in the first and last frame reaches both edges at full height, silence between", () => {
    const pts = top(0, 25);
    loudAt(pts[0], 0);
    loudAt(pts.at(-1), 25);
    expect(Math.min(...pts.map(([, h]) => h))).toBeCloseTo(SILENT, 2);
  });

  it("a short SFX trimmed to its last 9 frames: silent at the left cut, the transient at the right edge", () => {
    const pts = top(21, 7.5); // 7.5 px: one bar for what is silent, one for the transient
    expect(pts[0]![1]).toBeCloseTo(SILENT, 2);
    loudAt(pts.at(-1), 7.5);
  });

  it("a short SFX trimmed to its first 2 frames: the transient at the left edge", () => {
    const pts = top(0, 16); // shown in a 16 px box, wider than its 1.67 px of time
    loudAt(pts[0], 0);
  });

  /*
   * UX timing edge: at 25 px/s a column is 40 ms. Trimmed by one frame the clip starts at 33.3 ms, inside column 0, whose
   * centre lies before the cut. The partial columns at both cuts are measured over just the part inside the trim.
   */
  it("an impulse in a partial first column (35 ms, sourceIn 1 frame) shows at the left edge", () => {
    peaks = impulses(35);
    const pts = top(1, 20);
    loudAt(pts[0], 0);
    peaks = edges;
  });

  it("an impulse just before the trimmed end shows at the right edge", () => {
    peaks = impulses(830); // the clip shows source 33.3..833.3 ms (sourceIn 1 frame, 20 px)
    const pts = top(1, 20);
    loudAt(pts.at(-1), 20);
    peaks = edges;
  });

  /*
   * L18: a 2 s WAV with full-scale 5 ms pulses in its first and last frames. Engine peaks (media_peaks, 1000 bins a
   * second, 2000 for the file) drawn at 333 px/s, where a bar is 9 ms: the last bucket shows in the last bar.
   */
  it("engine peaks: a pulse in the final 5 ms of a 2 s file reaches the right edge at full height", () => {
    peaks = { rate: 1000, peak: Int16Array.from({ length: 2000 }, (_, i) => (i < 5 || i >= 1995 ? 32767 : 0)) };
    const ppf = 333 / FPS;
    const width = 2 * FPS * ppf;
    const { container } = render(<Waveform asset={{} as MediaAsset} sourceIn={0} width={width} ppf={ppf} fps={FPS} height={HEIGHT} top={TOP} />);
    const pts = bars(container.querySelector("path")!.getAttribute("d")!);
    loudAt(pts[0], 0);
    loudAt(pts.at(-1), width);
    // 15 ms are two bars: the one before the pulse is silent.
    expect(pts.at(-3)![1]).toBeCloseTo(SILENT, 2);
    peaks = edges;
  });

  it("impulses outside the trim, in the same partial columns, do not show", () => {
    peaks = impulses(20, 835);
    const pts = top(1, 20);
    expect(Math.max(...pts.map(([, h]) => h))).toBeCloseTo(SILENT, 2);
    peaks = edges;
  });
});
