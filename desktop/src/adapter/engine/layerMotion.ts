import type { Layer } from "../../domain/layers";
import { frameAt, add, parseTime, toNumber, type Rational } from "./time";
import type { Time } from "./wire";

/** One channel of a layer's motion (docs/motion.md): a value at rest, and what adds to it from when. */
export interface Channel {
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
  /** Which of several lanes of one property: a part of a character, an effect's value, or a value of a 3D scene. */
  part?: string;
  effect?: string;
  param?: string;
  keys?: { at: Time; value?: unknown }[];
}

/** What tells a layer's lanes of keys apart. */
export const laneKey = ({ property, part, effect, param }: Pick<RawLane, "property" | "part" | "effect" | "param">): string => (part || effect || param ? [property, part ?? "", effect ?? "", param ?? ""].join("|") : property);

/** What a character does: its poses, and the keys of its parts (docs/figures.md of the engine). */
export interface RawFigure {
  poses?: Record<string, unknown>;
  keyframes?: RawLane[];
  parts?: Record<string, { keyframes?: RawLane[]; pivot?: unknown; shapes?: object } | null>;
}
/** A layer's own lanes of keys and those of a character's poses and parts, each as set_keyframes names it. */
export const lanesOf = <L extends RawLane>({ keyframes = [], figure }: { keyframes?: L[]; figure?: RawFigure | null }): L[] =>
  figure ? [...keyframes, ...((figure.keyframes ?? []) as L[]), ...Object.entries(figure.parts ?? {}).flatMap(([part, p]) => ((p?.keyframes ?? []) as L[]).map((l) => ({ ...l, part })))] : keyframes;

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
    // One key is a fixed value. What a number counts has a section of its own.
    if (n > 1 && l.property !== "number") say(`${String(l.param ?? (l.part ? `${l.part} ${l.property}` : l.property === "color" ? "colour" : l.property)).replace(/[._-]/g, " ").replace(/^./, (c) => c.toUpperCase())}, ${n} keyframes`, l.keys![0]!.at);
  }
  return out.sort((a, b) => a.at - b.at);
}

/** The channels a motion can have (docs/motion.md), and the camera's. */
const CHANNELS = ["depth", "opacity", "squash", "tracking", "trim", "blur"] as const;

/** How long a track takes over all the letters it comes to one after the other. */
const lasts = (t: { duration?: Time; stagger?: Time }, letters: number) => toNumber(parseTime(t.duration ?? 0)) + toNumber(parseTime(t.stagger ?? 0)) * Math.max(0, letters - 1);
const lettersOf = (text: string | undefined) => [...(text ?? "").replace(/\s/g, "")].length;

/** The part of a lane a key belongs to: its keys as runs of change with rests between. */
function runsOf(keys: { at: Time; value?: unknown }[], duration: Rational | null, fps: number): number[][] {
  const at = keys.map((k) => toNumber(parseTime(k.at)) * fps);
  const runs: number[][] = [[0]];
  for (let i = 1; i < keys.length; i++) {
    if (JSON.stringify(keys[i]!.value) === JSON.stringify(keys[i - 1]!.value)) runs.push([i]);
    else runs.at(-1)!.push(i);
  }
  const end = duration ? toNumber(duration) * fps : Infinity;
  // In and at once out again: one run from end to end is both.
  return runs.flatMap((r) => {
    if (r.length < 3 || at[r[0]!]! > 2 || end - at[r.at(-1)!]! > 2) return [r];
    const half = r.filter((i) => at[i]! <= end / 2);
    return [half, r.slice(half.length)].filter((x) => x.length);
  });
}

/**
 * From when to when, in frames after a layer appears, something about it changes. `lane` and `keys`, or `channel` and
 * `track`, say what: a run of keys goes as one.
 */
export function movesOf(raw: { text?: string; motion?: RawMotion; keyframes?: RawLane[] }, duration: Rational | null, fps: Rational): { from: number; to: number; lane?: string; keys?: number[]; channel?: string; track?: number }[] {
  const rate = toNumber(fps);
  const letters = lettersOf(raw.text);
  return [
    ...channelsOf(raw.motion).flatMap(({ name, channel }) =>
      (channel.tracks ?? []).map((t, track) => {
        const from = toNumber(parseTime(t.start ?? 0)) * rate;
        return { from, to: from + lasts(t, letters) * rate, channel: name, track };
      }),
    ),
    ...(raw.keyframes ?? []).flatMap((l) =>
      (l.keys?.length ?? 0) < 2 ? [] : runsOf(l.keys!, duration, rate).map((keys) => ({ from: toNumber(parseTime(l.keys![keys[0]!]!.at)) * rate, to: toNumber(parseTime(l.keys![keys.at(-1)!]!.at)) * rate, lane: laneKey(l), keys })),
    ),
  ];
}

/** Each channel of a motion by its name; the camera's scale is "camera". */
export function channelsOf(motion: RawMotion | undefined): { name: string; channel: Channel }[] {
  const camera = (motion as { camera?: { scale?: Channel } } | undefined)?.camera?.scale;
  return [...CHANNELS.flatMap((name) => (motion?.[name] ? [{ name, channel: motion[name]! }] : [])), ...(camera ? [{ name: "camera", channel: camera }] : [])];
}
