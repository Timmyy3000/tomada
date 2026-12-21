import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../../domain/types";
import type { Peaks } from "../../media/peaks";
import { Waveform } from "../Waveform";

/*
 * 10D edges: sound at the cut shows at the cut. One second at 1 kHz, full scale only in the first and last frame
 * (30 fps) and silent between, drawn at 25 px/s. The envelope's first and last points sit on the clip's edges at the
 * transient's full height: no inset, no taper to zero.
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
const MID = (TOP + HEIGHT) / 2;
const FULL = (HEIGHT - TOP) / 2 - 2; // the band less its 2 px padding

/** The top half of the envelope as [x, height above the middle]. */
function top(sourceIn: number, width: number): [number, number][] {
  const { container } = render(<Waveform asset={{} as MediaAsset} sourceIn={sourceIn} x={0} width={width} ppf={25 / FPS} fps={FPS} height={HEIGHT} top={TOP} />);
  const pts = [...container.querySelector("path")!.getAttribute("d")!.matchAll(/[ML](-?[\d.]+) (-?[\d.]+)/g)].map((m) => [Number(m[1]), MID - Number(m[2])] as [number, number]);
  return pts.slice(0, pts.length / 2);
}

describe("10D waveform edges", () => {
  it("a transient in the first and last frame reaches both edges at full height, silence between", () => {
    const pts = top(0, 25);
    expect(pts[0]).toEqual([0, FULL]);
    expect(pts.at(-1)).toEqual([25, FULL]);
    expect(Math.min(...pts.map(([, h]) => h))).toBe(0);
  });

  it("a short SFX trimmed to its last 3 frames: silent at the left cut, the transient at the right edge", () => {
    const pts = top(27, 2.5);
    expect(pts[0]![0]).toBe(0);
    expect(pts[0]![1]).toBe(0);
    expect(pts.at(-1)).toEqual([2.5, FULL]);
  });

  it("a short SFX trimmed to its first 2 frames: the transient at the left edge", () => {
    const pts = top(0, 16); // shown in a 16 px box, wider than its 1.67 px of time
    expect(pts[0]).toEqual([0, FULL]);
  });

  /*
   * UX timing edge: at 25 px/s a column is 40 ms. Trimmed by one frame the clip starts at 33.3 ms, inside column 0, whose
   * centre lies before the cut. The partial columns at both cuts are measured over just the part inside the trim.
   */
  it("an impulse in a partial first column (35 ms, sourceIn 1 frame) shows at the left edge", () => {
    peaks = impulses(35);
    const pts = top(1, 20);
    expect(pts[0]).toEqual([0, FULL]);
    peaks = edges;
  });

  it("an impulse just before the trimmed end shows at the right edge", () => {
    peaks = impulses(830); // the clip shows source 33.3..833.3 ms (sourceIn 1 frame, 20 px)
    const pts = top(1, 20);
    expect(pts.at(-1)).toEqual([20, FULL]);
    peaks = edges;
  });

  it("impulses outside the trim, in the same partial columns, do not show", () => {
    peaks = impulses(20, 840);
    const pts = top(1, 20);
    expect(Math.max(...pts.map(([, h]) => h))).toBe(0);
    peaks = edges;
  });
});
