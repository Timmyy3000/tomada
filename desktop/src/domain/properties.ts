import { BLUR_RANGE, effectsOf } from "./effects";
import type { AnimatedProp, Clip, ClipSound, Ease, FrameSettings, Frames, Framing, Id, Keyframe, KeyTarget, KeyTrack, KeyValue, Point, TextStyle, Transform } from "./types";

/*
 * Clip properties as the Properties panel and viewer see them. Defaults live
 * here so a clip only stores what was changed. The engine (0.14) has clip
 * transform and framing, read only here; per-clip ducking and clip keyframes
 * are demo-only.
 */

export const DEFAULT_TRANSFORM: Transform = { x: 0, y: 0, scale: 100, rotation: 0, opacity: 100 };
export const DEFAULT_SOUND: ClipSound = { volumeDb: 0, fadeIn: 0, fadeOut: 0, duck: { on: false, depthDb: -12 } };
export const DEFAULT_FRAME: FrameSettings = { width: 1920, height: 1080, backdrop: "#000000" };
export const DEFAULT_TEXT: TextStyle = {
  words: "Title",
  font: "DM Sans",
  weight: "Semibold",
  size: 64,
  align: "center",
  color: "#FFFFFF",
  background: false,
};

/** Value ranges, used for clamping and for sliders. Volume follows the engine's gain range. */
export const RANGE: Record<AnimatedProp, { min: number; max: number }> = {
  x: { min: -10_000, max: 10_000 },
  y: { min: -10_000, max: 10_000 },
  scale: { min: 1, max: 1000 },
  rotation: { min: -3600, max: 3600 },
  opacity: { min: 0, max: 100 },
  volume: { min: -60, max: 24 },
  size: { min: 4, max: 800 },
};
export const DUCK_RANGE = { min: -60, max: -1 };

export const isText = (c: Clip) => c.text !== undefined;

export const transformOf = (c: Clip): Transform => ({ ...DEFAULT_TRANSFORM, ...c.transform });
export const soundOf = (c: Clip): ClipSound => ({ ...DEFAULT_SOUND, ...c.sound, duck: { ...DEFAULT_SOUND.duck, ...c.sound?.duck } });
export const framingOf = (c: Clip): Framing => c.framing ?? "stretch";

/** A target that holds a number: anything but position. */
export type NumberTarget = Exclude<KeyTarget, { property: "position" }>;
type AnyKey = Keyframe<KeyValue>;

export const POSITION = { property: "position" } as const;
/** An effect's radius as keys name it (the contract's tagged form). */
export const radiusTarget = (effect: Id) => ({ property: "effect", effect, param: "radius" }) as const;
export const sameTarget = (a: KeyTarget, b: KeyTarget) =>
  a.property === b.property && (a.property !== "effect" || (b.property === "effect" && a.effect === b.effect && a.param === b.param));
/** A string for a target, for React keys and sets only: the model and ops keep the tagged form. */
export const targetKey = (t: KeyTarget) => (t.property === "effect" ? `effect:${t.effect}:${t.param}` : t.property);
/** Just the tag, without keys or anything else riding along. */
const tagOf = (t: KeyTarget): KeyTarget => (t.property === "effect" ? { property: "effect", effect: t.effect, param: t.param } : { property: t.property });

/** The effect a target animates, if it is an effect's parameter. */
export const effectOfTarget = (c: Clip, t: KeyTarget) => (t.property === "effect" ? effectsOf(c).find((e) => e.id === t.effect) : undefined);
export const rangeOf = (t: NumberTarget) => (t.property === "effect" ? BLUR_RANGE : RANGE[t.property]);

/** The stored (un-animated) value of a property. */
export function baseValue(c: Clip, t: NumberTarget): number {
  switch (t.property) {
    case "effect":
      return effectOfTarget(c, t)?.radius ?? 0;
    case "volume":
      return soundOf(c).volumeDb;
    case "size":
      return (c.text ?? DEFAULT_TEXT).size;
    default:
      return transformOf(c)[t.property];
  }
}
export const basePosition = (c: Clip): Point => ({ x: transformOf(c).x, y: transformOf(c).y });
const baseOf = (c: Clip, t: KeyTarget): KeyValue => (t.property === "position" ? basePosition(c) : baseValue(c, t));

export function keyframesOf(c: Clip, t: typeof POSITION): Keyframe<Point>[];
export function keyframesOf(c: Clip, t: NumberTarget): Keyframe[];
export function keyframesOf(c: Clip, t: KeyTarget): AnyKey[];
export function keyframesOf(c: Clip, t: KeyTarget): AnyKey[] {
  return c.keyframes?.find((k) => sameTarget(k, t))?.keys ?? [];
}

/** A clip with a property's keys replaced; no keys drops its track, and no tracks drops `keyframes`. */
export function withTrack(c: Clip, t: KeyTarget, keys: AnyKey[]): Clip {
  const all = c.keyframes ?? [];
  const track = { ...tagOf(t), keys } as KeyTrack;
  const tracks = keys.length ? (all.some((k) => sameTarget(k, t)) ? all.map((k) => (sameTarget(k, t) ? track : k)) : [...all, track]) : all.filter((k) => !sameTarget(k, t));
  const { keyframes: _old, ...clip } = c;
  return tracks.length ? { ...clip, keyframes: tracks } : clip;
}

const EASE: Record<Ease, (t: number) => number> = {
  linear: (t) => t,
  ease_in: (t) => t * t,
  ease_out: (t) => 1 - (1 - t) * (1 - t),
  smooth: (t) => t * t * (3 - 2 * t),
};

const lerp = (a: KeyValue, b: KeyValue, p: number): KeyValue =>
  typeof a === "number" ? a + ((b as number) - a) * p : { x: a.x + ((b as Point).x - a.x) * p, y: a.y + ((b as Point).y - a.y) * p };

function keyValueAt(c: Clip, t: KeyTarget, frame: Frames): KeyValue {
  const keys = keyframesOf(c, t);
  if (keys.length === 0) return baseOf(c, t);
  const at = frame - c.start;
  const first = keys[0]!;
  const last = keys[keys.length - 1]!;
  if (at <= first.at) return first.value;
  if (at >= last.at) return last.value;
  const i = keys.findIndex((k) => k.at > at);
  const a = keys[i - 1]!;
  const b = keys[i]!;
  return lerp(a.value, b.value, eased(b, (at - a.at) / (b.at - a.at)));
}

/** A property's value at a timeline frame: keyframes hold before the first and after the last. */
export const valueAt = (c: Clip, t: NumberTarget, frame: Frames) => keyValueAt(c, t, frame) as number;
export const positionAt = (c: Clip, frame: Frames) => keyValueAt(c, POSITION, frame) as Point;

/** Progress 0..1 along a segment ending at `b`, after its easing (and the part of the curve it uses). */
function eased(b: AnyKey, t: number): number {
  const ease = EASE[b.ease];
  const [u0, u1] = b.span ?? [0, 1];
  const e0 = ease(u0);
  const e1 = ease(u1);
  return e1 === e0 ? t : (ease(u0 + (u1 - u0) * t) - e0) / (e1 - e0);
}

/** Where an offset inside the segment ending at `b` falls on its easing curve. */
function curvePos(a: AnyKey, b: AnyKey, at: Frames): number {
  const [u0, u1] = b.span ?? [0, 1];
  return u0 + ((u1 - u0) * (at - a.at)) / (b.at - a.at);
}

export const keyframeAt = (c: Clip, t: KeyTarget, frame: Frames): AnyKey | undefined => keyframesOf(c, t).find((k) => k.at === frame - c.start);

const within = (r: { min: number; max: number }, v: number) => Math.min(r.max, Math.max(r.min, v));
export const clamp = (t: NumberTarget, v: number) => within(rangeOf(t), v);
/** A value in its property's range; a position clamps each axis. */
export const clampValue = (t: KeyTarget, v: KeyValue): KeyValue =>
  t.property === "position" ? { x: within(RANGE.x, (v as Point).x), y: within(RANGE.y, (v as Point).y) } : clamp(t, v as number);

/**
 * The engine's `Framing::size`: a picture's size in frame pixels before its transform. A source of the
 * frame's shape is the frame exactly, whatever the framing; stretch is the frame; fit and fill scale by one factor.
 */
export function framedSize(frame: { width: number; height: number }, asset: { width?: number; height?: number } | undefined, framing: Framing) {
  const aw = asset?.width ?? frame.width;
  const ah = asset?.height ?? frame.height;
  if (aw * frame.height === ah * frame.width || framing === "stretch") return { width: frame.width, height: frame.height };
  const by = framing === "fill" ? Math.max(frame.width / aw, frame.height / ah) : Math.min(frame.width / aw, frame.height / ah);
  return { width: aw * by, height: ah * by };
}

/** Size of the clip's box in frame pixels at a scale, rounded. */
export function boxSize(frame: FrameSettings, asset: { width?: number; height?: number } | undefined, scale: number, framing: Framing = "stretch") {
  const s = framedSize(frame, asset, framing);
  return { width: Math.round(s.width * (scale / 100)), height: Math.round(s.height * (scale / 100)) };
}

/** A picture on the frame as the engine composites it: its framed box, centred and then moved, scaled and turned about its centre. */
export interface Placed {
  /** Box before scale and rotation, in frame pixels from the frame's top left. */
  left: number;
  top: number;
  width: number;
  height: number;
  /** The transform: centre offset from the frame's centre (frame pixels), scale factor, degrees clockwise, 0..1. */
  x: number;
  y: number;
  scale: number;
  rotation: number;
  opacity: number;
}

/** Where `c` draws at timeline `frame` (keyframes included). */
export function placedAt(seqFrame: { width: number; height: number }, c: Clip, asset: { width?: number; height?: number } | undefined, frame: Frames): Placed {
  const size = framedSize(seqFrame, asset, framingOf(c));
  const v = (property: "scale" | "rotation" | "opacity") => valueAt(c, { property }, frame);
  const { x, y } = positionAt(c, frame);
  return {
    left: seqFrame.width / 2 + x - size.width / 2,
    top: seqFrame.height / 2 + y - size.height / 2,
    width: size.width,
    height: size.height,
    x,
    y,
    scale: v("scale") / 100,
    rotation: v("rotation"),
    opacity: v("opacity") / 100,
  };
}

/** The engine's `Placed::covers`: no transform and a box over the whole frame, so nothing below shows. */
export const covers = (seqFrame: { width: number; height: number }, p: Placed) =>
  p.scale === 1 && p.rotation === 0 && p.opacity === 1 && p.x === 0 && p.y === 0 && p.width >= seqFrame.width && p.height >= seqFrame.height;

/** Patch carried by the "props" edit op. Nested groups merge; keyframes are edited with the "keyframe" op. */
export interface ClipPatch {
  transform?: Partial<Transform>;
  framing?: Framing;
  sound?: Partial<Omit<ClipSound, "duck">> & { duck?: Partial<ClipSound["duck"]> };
  text?: Partial<TextStyle>;
}

export function patchClip(c: Clip, patch: ClipPatch): Clip {
  const next: Clip = { ...c };
  if (patch.transform) next.transform = { ...c.transform, ...patch.transform };
  if (patch.framing) next.framing = patch.framing;
  if (patch.sound) {
    const { duck, ...rest } = patch.sound;
    next.sound = { ...c.sound, ...rest, ...(duck || c.sound?.duck ? { duck: { ...soundOf(c).duck, ...c.sound?.duck, ...duck } } : {}) };
  }
  if (patch.text && c.text) next.text = { ...c.text, ...patch.text };
  return next;
}

/** Restore the defaults of one panel section. */
export function resetSection(c: Clip, section: "transform" | "sound" | "text"): Clip {
  const { keyframes: _old, ...next }: Clip = { ...c };
  const owned: string[] = section === "transform" ? ["position", "scale", "rotation", "opacity"] : section === "sound" ? ["volume"] : c.text ? ["size"] : [];
  if (section === "transform") delete next.transform;
  else if (section === "sound") delete next.sound;
  else if (c.text) next.text = { ...DEFAULT_TEXT, words: c.text.words };
  const tracks = (c.keyframes ?? []).filter((k) => !owned.includes(k.property));
  return tracks.length ? { ...next, keyframes: tracks } : next;
}

const withoutSpan = ({ span: _span, ...k }: AnyKey): AnyKey => k;

/** Add or replace a keyframe at `at` (frames from clip start); the value lands in range. A new key eases linearly, as the contract's set_keyframe does. */
export function setKeyframe(c: Clip, t: KeyTarget, at: Frames, value: KeyValue, ease?: Ease): Clip {
  const prev = keyframesOf(c, t).find((k) => k.at === at);
  // A new key splits a segment, and a new easing replaces the curve: either way the following
  // key's (or this key's) curve part no longer applies.
  // Only the key ending the split segment changes; later segments are untouched.
  const next = prev ? undefined : keyframesOf(c, t).find((k) => k.at > at);
  const keys = keyframesOf(c, t)
    .filter((k) => k.at !== at)
    .map((k) => (k === next && k.span ? withoutSpan(k) : k));
  const key: AnyKey = { at, value: clampValue(t, value), ease: ease ?? prev?.ease ?? "linear" };
  if (prev?.span && (ease === undefined || ease === prev.ease)) key.span = prev.span;
  keys.push(key);
  keys.sort((a, b) => a.at - b.at);
  return withTrack(c, t, keys);
}

/** Remove a keyframe; removing the last one keeps its value as the stored value so nothing jumps. */
export function removeKeyframe(c: Clip, t: KeyTarget, at: Frames): Clip {
  const all = keyframesOf(c, t);
  const gone = all.find((k) => k.at === at);
  if (!gone) return c;
  // The key after the removed one now ends a longer segment: its remembered curve part no longer applies.
  const after = all.find((k) => k.at > at);
  const keys = all.filter((k) => k !== gone).map((k) => (k === after && k.span ? withoutSpan(k) : k));
  const next = withTrack(c, t, keys);
  return keys.length ? next : withBase(next, t, gone.value);
}

/** Set a property's stored value. */
export function withBase(c: Clip, t: KeyTarget, value: KeyValue): Clip {
  if (t.property === "position") return patchClip(c, { transform: clampValue(t, value) as Point });
  const v = clamp(t, value as number);
  if (t.property === "effect") return { ...c, effects: effectsOf(c).map((e) => (e.id === t.effect ? { ...e, radius: v } : e)) };
  if (t.property === "volume") return patchClip(c, { sound: { volumeDb: v } });
  if (t.property === "size") return patchClip(c, { text: { size: v } });
  return patchClip(c, { transform: { [t.property]: v } });
}

/**
 * Typing a value: with keyframes on the property it sets a keyframe at the
 * playhead (as editors do), otherwise it changes the stored value. For
 * position, `axis` names the one typed; the other keeps its value there.
 */
export function editValue(c: Clip, t: KeyTarget, value: number, frame: Frames, axis?: "x" | "y"): Clip {
  const typed: KeyValue = t.property === "position" ? { ...positionAt(c, frame), [axis ?? "x"]: value } : value;
  if (keyframesOf(c, t).length === 0) return withBase(c, t, typed);
  const at = Math.min(Math.max(frame - c.start, 0), c.duration - 1);
  return setKeyframe(c, t, at, typed);
}

/**
 * Keep a clip's animation over the part [from, to) of it (frames from its start)
 * and count keyframes from `from`. Where a segment is cut by a new edge, a key
 * with the value there is added and the segment keeps its exact shape through
 * `span`, whatever its easing. No key is left outside the kept part. A negative
 * `from` (the start extended earlier) only shifts keys later.
 */
export function cropKeyframes(c: Clip, from: Frames, to: Frames): Clip["keyframes"] {
  if (!c.keyframes) return undefined;
  const out: KeyTrack[] = [];
  const last = to - from - 1;
  for (const track of c.keyframes) {
    const keys: AnyKey[] = track.keys;
    if (!keys.length) continue;
    const valueAtOffset = (at: Frames) => keyValueAt(c, track, c.start + at);
    /** The segment strictly containing an offset, if any. */
    const segment = (at: Frames) => {
      const i = keys.findIndex((k) => k.at > at);
      return i > 0 && keys[i - 1]!.at < at ? { a: keys[i - 1]!, b: keys[i]! } : null;
    };
    const head = segment(from);
    const tail = segment(from + last);
    const kept: AnyKey[] = keys
      .filter((k) => k.at >= from && k.at <= from + last)
      .map((k) => {
        const moved: AnyKey = { ...k, at: k.at - from };
        // The first kept key's incoming segment now starts at the new edge.
        if (head && k === head.b) moved.span = [curvePos(head.a, head.b, from), head.b.span?.[1] ?? 1];
        return moved;
      });
    if (from > 0 && !kept.some((k) => k.at === 0) && keys.some((k) => k.at < from)) kept.unshift({ at: 0, value: valueAtOffset(from), ease: "linear" });
    if (!kept.some((k) => k.at === last) && keys.some((k) => k.at > from + last)) {
      const end: AnyKey = { at: last, value: valueAtOffset(from + last), ease: tail?.b.ease ?? "linear" };
      if (tail) {
        const start = head && head.b === tail.b ? curvePos(head.a, head.b, from) : (tail.b.span?.[0] ?? 0);
        end.span = [start, curvePos(tail.a, tail.b, from + last)];
      }
      kept.push(end);
    }
    out.push({ ...tagOf(track), keys: kept } as KeyTrack);
  }
  return out.length ? out : undefined;
}

/** Linear amplitude for decibels. */
export const dbToGain = (db: number) => Math.pow(10, db / 20);

/**
 * Retime a key and keep its value and easing (the contract's move_keyframe). Nothing changes when there is no key
 * at `from`, `to` already has one, or `to` is outside the clip. The curves around both places start whole again.
 */
export function moveKeyframe(c: Clip, t: KeyTarget, from: Frames, to: Frames): Clip {
  const all = keyframesOf(c, t);
  const key = all.find((k) => k.at === from);
  if (!key || from === to || all.some((k) => k.at === to) || to < 0 || to >= c.duration) return c;
  const near = new Set([all.find((k) => k.at > from), all.find((k) => k.at > to)]);
  const keys = all
    .filter((k) => k !== key)
    .map((k) => (near.has(k) && k.span ? withoutSpan(k) : k))
    .concat({ ...withoutSpan(key), at: to })
    .sort((a, b) => a.at - b.at);
  return withTrack(c, t, keys);
}

/** Remove every key of a property (the contract's clear_keyframes); its stored value takes over again. */
export const clearKeyframes = (c: Clip, t: KeyTarget): Clip => (keyframesOf(c, t).length ? withTrack(c, t, []) : c);
