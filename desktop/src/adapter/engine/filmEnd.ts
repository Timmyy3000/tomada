import { add, parseTime, rational, type Rational } from "./time";
import type { Time } from "./wire";

/**
 * Where a film ends, in seconds, by the engine's rule (`timeline::end`): with its last clip or timed layer, or its last
 * sound when that ends later. `cut`: that sound goes on for less than a frame, which would only make one frame more, so
 * the film ends with the last frame of the picture. Exact, as the engine counts it.
 */
export function filmEnd(clips: readonly { stream: string; start: Time; duration: Time }[], layers: unknown, fps: Rational): { end: Rational; cut: boolean } {
  const zero = rational(0n);
  const less = (a: Rational, b: Rational) => a.n * b.d < b.n * a.d;
  const later = (a: Rational, b: Rational) => (less(a, b) ? b : a);
  const ends = (all: readonly { start?: Time; duration?: Time | null }[]) => all.reduce((end, c) => later(end, add(parseTime(c.start ?? "0"), parseTime(c.duration ?? "0"))), zero);
  const timed = (Array.isArray(layers) ? (layers as { start?: Time; duration?: Time | null }[]) : []).filter((l) => l.duration !== undefined && l.duration !== null);
  const picture = later(ends(clips.filter((c) => c.stream === "video")), ends(timed));
  const sound = ends(clips.filter((c) => c.stream === "audio"));
  if (picture.n <= 0n || !less(picture, sound)) return { end: later(picture, sound), cut: false };
  // In frames: neither is ever negative.
  const [shown, heard] = [picture, sound].map((t) => rational(t.n * fps.n, t.d * fps.d)) as [Rational, Rational];
  const ceil = (t: Rational) => (t.n + t.d - 1n) / t.d;
  if (ceil(heard) <= ceil(shown) || !less(heard, add(shown, rational(1n)))) return { end: sound, cut: false };
  return { end: rational(ceil(shown) * fps.d, fps.n), cut: true };
}
