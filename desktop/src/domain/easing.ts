/** The contract's keyframe easings, for drawing a preview without the engine. The engine's own are in src/easing.rs. */
import type { Ease } from "./types";

type Curve = (p: number) => number;

const NAMED: Record<Extract<Ease, string>, Curve> = {
  linear: (p) => p,
  ease_in: (p) => p * p,
  ease_out: (p) => 1 - (1 - p) * (1 - p),
  smooth: (p) => p * p * (3 - 2 * p),
  back: (p) => 1 - (1 - p) ** 2 * (2.70158 * (1 - p) - 1.70158),
  spring: (p) => {
    const rest = Math.exp(-7);
    const decay = (Math.exp(-7 * p) - rest) / (1 - rest);
    const turn = 4 * Math.PI * p;
    return 1 - decay * (Math.cos(turn) + (7 / (4 * Math.PI)) * Math.sin(turn));
  },
  hold: () => 0,
  jump: () => 1,
};

/** The CSS curve: the value where x is p, found by halving. */
function bezier([x1, y1, x2, y2]: readonly [number, number, number, number], p: number): number {
  const along = (a: number, b: number, t: number) => 3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t * t * b + t ** 3;
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 40; i++) {
    const mid = (lo + hi) / 2;
    if (along(x1, x2, mid) < p) lo = mid;
    else hi = mid;
  }
  return along(y1, y2, (lo + hi) / 2);
}

/** How far along the value is at progress `p` of the way into a key. An easing from a newer engine reads as linear. */
export function eased(ease: Ease, p: number): number {
  // On the key before it too: the engine shows this key's value there.
  if (ease === "jump") return 1;
  if (p <= 0 || p >= 1) return Math.min(1, Math.max(0, p));
  if (typeof ease !== "string") return ease.cubic_bezier ? bezier(ease.cubic_bezier, p) : p;
  return (NAMED[ease] ?? NAMED.linear)(p);
}
