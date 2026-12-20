/**
 * Exact engine time <-> UI frames.
 *
 * The engine stores every time as an exact rational number of seconds, written
 * as "n" or "n/d". The UI works in integer frames at the sequence rate, which
 * is itself rational ("30", "30000/1001").
 *
 * Rounding rule (the engine's own grid rule): a time t lands on frame
 * ceil(t * fps), the first output frame at or after it. A clip's duration in
 * frames is ceil(end * fps) - ceil(start * fps), so start + duration is exactly
 * the frame where the engine stops showing it. Times on the frame grid (all
 * times this client sends) convert exactly both ways; only times placed off
 * the grid by another client are rounded. Source durations round down, so the
 * UI never offers source the engine would refuse.
 */

export interface Rational {
  n: bigint;
  /** Always > 0. */
  d: bigint;
}

const abs = (x: bigint) => (x < 0n ? -x : x);
function gcd(a: bigint, b: bigint): bigint {
  a = abs(a);
  b = abs(b);
  while (b) [a, b] = [b, a % b];
  return a;
}

export function rational(n: bigint, d: bigint = 1n): Rational {
  if (d === 0n) throw new Error("zero denominator");
  if (d < 0n) [n, d] = [-n, -d];
  const g = gcd(n, d) || 1n;
  return { n: n / g, d: d / g };
}

/** Parse "3", "-3/2", or an integer. Throws on anything else. */
export function parseTime(v: string | number): Rational {
  if (typeof v === "number") {
    if (!Number.isInteger(v)) throw new Error(`not an exact time: ${v}`);
    return rational(BigInt(v));
  }
  const m = /^(-?\d+)(?:\/(\d+))?$/.exec(v.trim());
  if (!m) throw new Error(`not an exact time: ${JSON.stringify(v)}`);
  return rational(BigInt(m[1]!), BigInt(m[2] ?? "1"));
}

export function formatTime(r: Rational): string {
  const x = rational(r.n, r.d);
  return x.d === 1n ? x.n.toString() : `${x.n}/${x.d}`;
}

export const add = (a: Rational, b: Rational) => rational(a.n * b.d + b.n * a.d, a.d * b.d);
export const sub = (a: Rational, b: Rational) => rational(a.n * b.d - b.n * a.d, a.d * b.d);
export const mul = (a: Rational, b: Rational) => rational(a.n * b.n, a.d * b.d);
export const eq = (a: Rational, b: Rational) => a.n * b.d === b.n * a.d;

function floorDiv(n: bigint, d: bigint): bigint {
  const q = n / d;
  return n % d !== 0n && n < 0n !== d < 0n ? q - 1n : q;
}
const ceilDiv = (n: bigint, d: bigint) => -floorDiv(-n, d);

function toSafe(x: bigint): number {
  const v = Number(x);
  if (!Number.isSafeInteger(v)) throw new Error("frame number out of range");
  return v;
}

/** The frame a time lands on: ceil(t * fps). */
export function frameAt(t: Rational, fps: Rational): number {
  const x = mul(t, fps);
  return toSafe(ceilDiv(x.n, x.d));
}

/** Whole frames that fit in a length: floor(len * fps). */
export function framesIn(len: Rational, fps: Rational): number {
  const x = mul(len, fps);
  return toSafe(floorDiv(x.n, x.d));
}

/** Exact time of a frame boundary: frames / fps. */
export function frameTime(frames: number, fps: Rational): Rational {
  if (!Number.isSafeInteger(frames)) throw new Error(`not a whole frame: ${frames}`);
  return rational(BigInt(frames) * fps.d, fps.n);
}

/** Exact engine time string for a frame count. */
export const framesToTime = (frames: number, fps: Rational): string => formatTime(frameTime(frames, fps));

/** Frames of a span [start, start + duration) on the grid. */
export function spanFrames(start: Rational, duration: Rational, fps: Rational): { start: number; duration: number } {
  const s = frameAt(start, fps);
  return { start: s, duration: frameAt(add(start, duration), fps) - s };
}

export const toNumber = (r: Rational): number => Number(r.n) / Number(r.d);
