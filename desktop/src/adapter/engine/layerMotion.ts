import type { Layer } from "../../domain/layers";
import { frameAt, add, parseTime, toNumber, type Rational } from "./time";
import type { Time } from "./wire";

/** One channel of a layer's motion (docs/motion.md): a value at rest, and what adds to it from when. */
interface Channel {
  base?: number;
  tracks?: { amount: number; start?: Time; duration?: Time; stagger?: Time }[];
}
export interface RawMotion {
  start?: Time;
  duration?: Time;
  depth?: Channel;
  opacity?: Channel;
  squash?: Channel;
  tracking?: Channel;
  trim?: Channel;
  blur?: Channel;
  projection?: { focal?: number; vanish_x?: number; vanish_y?: number };
}
export interface RawLane {
  property: string;
  keys?: { at: Time; value?: unknown }[];
}

const instant = (t: Time | undefined) => t === undefined || toNumber(parseTime(t)) === 0;

/** Text moved in depth goes towards the vanishing point: far to one side of the picture that is a slide, in it a change of size. */
function depthWords(depth: number, arrives: boolean, at: { x: number; y: number }, p: RawMotion["projection"]): string {
  const focal = p?.focal ?? 1000;
  const toward = (vanish: number | undefined, from: number) => (vanish === undefined ? 0 : ((vanish - from) * depth) / (focal + depth));
  const [dx, dy] = [toward(p?.vanish_x, at.x), toward(p?.vanish_y, at.y)];
  // It starts there and comes to rest, or leaves for there.
  const [mx, my] = arrives ? [-dx, -dy] : [dx, dy];
  const where = arrives ? " into place" : " away";
  if (Math.max(Math.abs(mx), Math.abs(my)) < 4) return (depth > 0) === arrives ? `Grows${where}` : `Shrinks${where}`;
  return `Moves ${Math.abs(mx) > Math.abs(my) ? (mx > 0 ? "right" : "left") : my > 0 ? "down" : "up"}${where}`;
}

/** What a layer's motion and keys do, in words, and the frame each begins. */
export function animationOf(motion: RawMotion | undefined, lanes: RawLane[] | undefined, start: Rational, at: { x: number; y: number }, fps: Rational): NonNullable<Layer["animation"]> {
  const out: NonNullable<Layer["animation"]> = [];
  const say = (what: string, after: Time | undefined) => {
    const frame = frameAt(add(start, parseTime(after ?? 0)), fps);
    if (!out.some((a) => a.at === frame && a.what === what)) out.push({ at: frame, what });
  };
  const each = (c: Channel | undefined, words: (t: NonNullable<Channel["tracks"]>[number], base: number) => string) => {
    for (const t of c?.tracks ?? []) if (t.amount) say(words(t, c!.base ?? 0), t.start);
  };
  each(motion?.opacity, (t) => {
    const letters = instant(t.duration) && !instant(t.stagger);
    return letters ? (t.amount > 0 ? "Appears letter by letter" : "Goes letter by letter") : t.amount > 0 ? "Fades in" : "Fades out";
  });
  each(motion?.depth, (t, base) => {
    const arrives = Math.abs(base + t.amount) < Math.abs(base);
    return depthWords(arrives ? base : base + t.amount, arrives, at, motion?.projection);
  });
  each(motion?.trim, (t) => (t.amount > 0 ? "Draws itself" : "Undraws itself"));
  each(motion?.blur, (t) => (t.amount < 0 ? "Comes into focus" : "Blurs"));
  each(motion?.squash, () => "Stretches");
  each(motion?.tracking, (t) => (t.amount > 0 ? "Letters spread" : "Letters close up"));
  for (const l of lanes ?? []) {
    const n = l.keys?.length ?? 0;
    // One key is a fixed value.
    if (n > 1) say(`${l.property[0]!.toUpperCase()}${l.property.slice(1)}, ${n} keyframes`, l.keys![0]!.at);
  }
  return out.sort((a, b) => a.at - b.at);
}
