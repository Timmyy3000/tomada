import type { Peaks } from "../features/media/peaks";

/**
 * Ten minutes of sound at 100 Hz for layout tests and the conformance page (jsdom
 * can't decode, and the page's files don't exist): a lobe about every 0.3 s,
 * swinging from about -41 dB to -2 dB, so the dB waveform pinches like the 10D drawing.
 */
const RATE = 100;
const max = Float32Array.from({ length: 600 * RATE }, (_, i) => {
  const t = i / RATE;
  const lobe = (0.15 + 0.85 * Math.abs(Math.sin(t * 10.2)) ** 3) * (0.7 + 0.3 * Math.abs(Math.sin(t * 1.3)));
  return 10 ** ((-48 + 46 * lobe) / 20);
});
export const fakePeaks: Peaks = { rate: RATE, max, min: max.map((v) => -v) };
