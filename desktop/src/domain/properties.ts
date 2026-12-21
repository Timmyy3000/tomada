import { BLUR_RANGE, effectsOf } from "./effects";
import type { AnimatedProp, Clip, ClipSound, Easing, FrameSettings, Frames, Framing, Keyframe, KeyProp, TextStyle, Transform } from "./types";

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

/** The effect an `fx:<id>` property animates, if it is one. */
export const effectOfProp = (c: Clip, prop: KeyProp) => (prop.startsWith("fx:") ? effectsOf(c).find((e) => `fx:${e.id}` === prop) : undefined);
export const isEffectProp = (prop: KeyProp): prop is `fx:${string}` => prop.startsWith("fx:");
export const rangeOf = (prop: KeyProp) => (isEffectProp(prop) ? BLUR_RANGE : RANGE[prop]);

/** The stored (un-animated) value of a property. */
export function baseValue(c: Clip, prop: KeyProp): number {
  if (isEffectProp(prop)) return effectOfProp(c, prop)?.radius ?? 0;
  switch (prop) {
    case "volume":
      return soundOf(c).volumeDb;
    case "size":
      return (c.text ?? DEFAULT_TEXT).size;
    default:
      return transformOf(c)[prop];
  }
}

export const keyframesOf = (c: Clip, prop: KeyProp): Keyframe[] => c.keyframes?.[prop] ?? [];

const EASE: Record<Easing, (t: number) => number> = {
  linear: (t) => t,
  easeIn: (t) => t * t,
  easeOut: (t) => 1 - (1 - t) * (1 - t),
  smooth: (t) => t * t * (3 - 2 * t),
};

/** A property's value at a timeline frame: keyframes hold before the first and after the last. */
export function valueAt(c: Clip, prop: KeyProp, frame: Frames): number {
  const keys = keyframesOf(c, prop);
  if (keys.length === 0) return baseValue(c, prop);
  const at = frame - c.start;
  const first = keys[0]!;
  const last = keys[keys.length - 1]!;
  if (at <= first.at) return first.value;
  if (at >= last.at) return last.value;
  const i = keys.findIndex((k) => k.at > at);
  const a = keys[i - 1]!;
  const b = keys[i]!;
  return a.value + (b.value - a.value) * eased(b, (at - a.at) / (b.at - a.at));
}

/** Progress 0..1 along a segment ending at `b`, after its easing (and the part of the curve it uses). */
function eased(b: Keyframe, t: number): number {
  const ease = EASE[b.easing];
  const [u0, u1] = b.span ?? [0, 1];
  const e0 = ease(u0);
  const e1 = ease(u1);
  return e1 === e0 ? t : (ease(u0 + (u1 - u0) * t) - e0) / (e1 - e0);
}

/** Where an offset inside the segment ending at `b` falls on its easing curve. */
function curvePos(a: Keyframe, b: Keyframe, at: Frames): number {
  const [u0, u1] = b.span ?? [0, 1];
  return u0 + ((u1 - u0) * (at - a.at)) / (b.at - a.at);
}

export const keyframeAt = (c: Clip, prop: KeyProp, frame: Frames): Keyframe | undefined =>
  keyframesOf(c, prop).find((k) => k.at === frame - c.start);

export const clamp = (prop: KeyProp, v: number) => Math.min(rangeOf(prop).max, Math.max(rangeOf(prop).min, v));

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
  const v = (p: "x" | "y" | "scale" | "rotation" | "opacity") => valueAt(c, p, frame);
  return {
    left: seqFrame.width / 2 + v("x") - size.width / 2,
    top: seqFrame.height / 2 + v("y") - size.height / 2,
    width: size.width,
    height: size.height,
    x: v("x"),
    y: v("y"),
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
  const next: Clip = { ...c };
  const keys = { ...c.keyframes };
  if (section === "transform") {
    delete next.transform;
    for (const p of ["x", "y", "scale", "rotation", "opacity"] as const) delete keys[p];
  } else if (section === "sound") {
    delete next.sound;
    delete keys.volume;
  } else if (c.text) {
    next.text = { ...DEFAULT_TEXT, words: c.text.words };
    delete keys.size;
  }
  if (Object.keys(keys).length) next.keyframes = keys;
  else delete next.keyframes;
  return next;
}

const withoutSpan = ({ span: _span, ...k }: Keyframe): Keyframe => k;

/** Add or replace a keyframe at `at` (frames from clip start); the value lands in range. */
export function setKeyframe(c: Clip, prop: KeyProp, at: Frames, value: number, easing?: Easing): Clip {
  const prev = keyframesOf(c, prop).find((k) => k.at === at);
  // A new key splits a segment, and a new easing replaces the curve: either way the following
  // key's (or this key's) curve part no longer applies.
  // Only the key ending the split segment changes; later segments are untouched.
  const next = prev ? undefined : keyframesOf(c, prop).find((k) => k.at > at);
  const keys = keyframesOf(c, prop)
    .filter((k) => k.at !== at)
    .map((k) => (k === next && k.span ? withoutSpan(k) : k));
  const key: Keyframe = { at, value: clamp(prop, value), easing: easing ?? prev?.easing ?? "smooth" };
  if (prev?.span && (easing === undefined || easing === prev.easing)) key.span = prev.span;
  keys.push(key);
  keys.sort((a, b) => a.at - b.at);
  return { ...c, keyframes: { ...c.keyframes, [prop]: keys } };
}

/** Remove a keyframe; removing the last one keeps its value as the stored value so nothing jumps. */
export function removeKeyframe(c: Clip, prop: KeyProp, at: Frames): Clip {
  const all = keyframesOf(c, prop);
  const gone = all.find((k) => k.at === at);
  if (!gone) return c;
  // The key after the removed one now ends a longer segment: its remembered curve part no longer applies.
  const after = all.find((k) => k.at > at);
  const keys = all.filter((k) => k !== gone).map((k) => (k === after && k.span ? withoutSpan(k) : k));
  const keyframes = { ...c.keyframes };
  if (keys.length) keyframes[prop] = keys;
  else delete keyframes[prop];
  let next: Clip = { ...c, keyframes };
  if (!Object.keys(keyframes).length) delete next.keyframes;
  if (!keys.length) next = withBase(next, prop, gone.value);
  return next;
}

/** Set a property's stored value. */
export function withBase(c: Clip, prop: KeyProp, value: number): Clip {
  const v = clamp(prop, value);
  if (isEffectProp(prop)) return { ...c, effects: effectsOf(c).map((e) => (`fx:${e.id}` === prop ? { ...e, radius: v } : e)) };
  if (prop === "volume") return patchClip(c, { sound: { volumeDb: v } });
  if (prop === "size") return patchClip(c, { text: { size: v } });
  return patchClip(c, { transform: { [prop]: v } });
}

/**
 * Typing a value: with keyframes on the property it sets a keyframe at the
 * playhead (as editors do), otherwise it changes the stored value.
 */
export function editValue(c: Clip, prop: KeyProp, value: number, frame: Frames): Clip {
  if (keyframesOf(c, prop).length === 0) return withBase(c, prop, value);
  const at = Math.min(Math.max(frame - c.start, 0), c.duration - 1);
  return setKeyframe(c, prop, at, value);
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
  const out: NonNullable<Clip["keyframes"]> = {};
  const last = to - from - 1;
  for (const prop of Object.keys(c.keyframes) as AnimatedProp[]) {
    const keys = keyframesOf(c, prop);
    if (!keys.length) continue;
    const valueAtOffset = (at: Frames) => valueAt(c, prop, c.start + at);
    /** The segment strictly containing an offset, if any. */
    const segment = (at: Frames) => {
      const i = keys.findIndex((k) => k.at > at);
      return i > 0 && keys[i - 1]!.at < at ? { a: keys[i - 1]!, b: keys[i]! } : null;
    };
    const head = segment(from);
    const tail = segment(from + last);
    const kept: Keyframe[] = keys
      .filter((k) => k.at >= from && k.at <= from + last)
      .map((k) => {
        const moved: Keyframe = { ...k, at: k.at - from };
        // The first kept key's incoming segment now starts at the new edge.
        if (head && k === head.b) moved.span = [curvePos(head.a, head.b, from), head.b.span?.[1] ?? 1];
        return moved;
      });
    if (from > 0 && !kept.some((k) => k.at === 0) && keys.some((k) => k.at < from)) kept.unshift({ at: 0, value: valueAtOffset(from), easing: "linear" });
    if (!kept.some((k) => k.at === last) && keys.some((k) => k.at > from + last)) {
      const end: Keyframe = { at: last, value: valueAtOffset(from + last), easing: tail?.b.easing ?? "linear" };
      if (tail) {
        const start = head && head.b === tail.b ? curvePos(head.a, head.b, from) : (tail.b.span?.[0] ?? 0);
        end.span = [start, curvePos(tail.a, tail.b, from + last)];
      }
      kept.push(end);
    }
    out[prop] = kept;
  }
  return Object.keys(out).length ? out : undefined;
}

/** Linear amplitude for decibels. */
export const dbToGain = (db: number) => Math.pow(10, db / 20);

/**
 * Retime a key and keep its value and easing (the contract's move_keyframe). Nothing changes when there is no key
 * at `from`, `to` already has one, or `to` is outside the clip. The curves around both places start whole again.
 */
export function moveKeyframe(c: Clip, prop: KeyProp, from: Frames, to: Frames): Clip {
  const all = keyframesOf(c, prop);
  const key = all.find((k) => k.at === from);
  if (!key || from === to || all.some((k) => k.at === to) || to < 0 || to >= c.duration) return c;
  const near = new Set([all.find((k) => k.at > from), all.find((k) => k.at > to)]);
  const keys = all
    .filter((k) => k !== key)
    .map((k) => (near.has(k) && k.span ? withoutSpan(k) : k))
    .concat({ ...withoutSpan(key), at: to })
    .sort((a, b) => a.at - b.at);
  return { ...c, keyframes: { ...c.keyframes, [prop]: keys } };
}

/** Remove every key of a property (the contract's clear_keyframes); its stored value takes over again. */
export function clearKeyframes(c: Clip, prop: KeyProp): Clip {
  if (!keyframesOf(c, prop).length) return c;
  const { [prop]: _gone, ...rest } = c.keyframes ?? {};
  const { keyframes: _k, ...clip } = c;
  return Object.keys(rest).length ? { ...clip, keyframes: rest } : clip;
}
