import { BLUR_RANGE, effectsOf } from "./effects";
import { eased } from "./easing";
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
/**
 * Where the engine stops an eased value (src/timeline.rs): back and spring run past their keys. Wider than the sliders
 * above, which a project made elsewhere isn't held to. A turn is limited at its keys only.
 */
const DRAWN: Record<NumberTarget["property"], { min: number; max: number }> = { ...RANGE, scale: { min: 1, max: 10_000 }, rotation: { min: -Infinity, max: Infinity }, effect: BLUR_RANGE };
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

const lerp = (a: KeyValue, b: KeyValue, p: number): KeyValue =>
  typeof a === "number" ? a + ((b as number) - a) * p : { x: a.x + ((b as Point).x - a.x) * p, y: a.y + ((b as Point).y - a.y) * p };

function keyValueAt(c: Clip, t: KeyTarget, frame: Frames): KeyValue {
  const keys = keyframesOf(c, t);
  return keys.length ? keysAt(keys, t.property as NumberTarget["property"], frame - c.start) : baseOf(c, t);
}

/** What keys come to at a time of their own: held before the first and after the last. */
export function keysAt(keys: readonly AnyKey[], property: KeyTarget["property"], at: Frames): KeyValue {
  const first = keys[0]!;
  const last = keys[keys.length - 1]!;
  if (at < first.at) return first.value;
  if (at >= last.at) return last.value;
  const i = keys.findIndex((k) => k.at > at);
  const a = keys[i - 1]!;
  const b = keys[i]!;
  const value = lerp(a.value, b.value, eased(b.ease, (at - a.at) / (b.at - a.at)));
  return typeof value === "number" ? within(DRAWN[property as NumberTarget["property"]], value) : value;
}

/** A property's value at a timeline frame: keyframes hold before the first and after the last. */
export const valueAt = (c: Clip, t: NumberTarget, frame: Frames) => keyValueAt(c, t, frame) as number;
export const positionAt = (c: Clip, frame: Frames) => keyValueAt(c, POSITION, frame) as Point;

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

/** How a new key at `at` comes in: where the value stands still between two keys it stays so, else linearly, as the contract's set_keyframe does. */
export function easeOfNew(keys: readonly AnyKey[], at: Frames): Ease {
  const next = keys.findIndex((k) => k.at > at);
  const ease = next > 0 ? keys[next]!.ease : "linear";
  return ease === "hold" || ease === "jump" ? ease : "linear";
}

/** Add or replace a keyframe at `at` (frames from clip start); the value lands in range. */
export function setKeyframe(c: Clip, t: KeyTarget, at: Frames, value: KeyValue, ease?: Ease): Clip {
  const all = keyframesOf(c, t);
  const prev = all.find((k) => k.at === at);
  const keys = all.filter((k) => k.at !== at);
  keys.push({ at, value: clampValue(t, value), ease: ease ?? prev?.ease ?? easeOfNew(all, at) });
  keys.sort((a, b) => a.at - b.at);
  return withTrack(c, t, keys);
}

/** Remove a keyframe (remove_keyframe). Removing the last one brings the static value back, as the contract has it. */
export function removeKeyframe(c: Clip, t: KeyTarget, at: Frames): Clip {
  const all = keyframesOf(c, t);
  return all.some((k) => k.at === at) ? withTrack(c, t, all.filter((k) => k.at !== at)) : c;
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

/** Where a value typed at timeline `frame` puts its key, frames from the clip's start: at the playhead, on the clip. */
export function typedKey(c: Clip, t: KeyTarget, frame: Frames): Frames {
  const at = Math.min(Math.max(frame - c.start, 0), c.duration - 1);
  const keys = keyframesOf(c, t);
  const next = keys.findIndex((k) => k.at > at);
  return next > 0 && keys[next]!.ease === "jump" ? keys[next]!.at : at;
}

/**
 * Typing a value: with keyframes on the property it sets a keyframe at the
 * playhead (as editors do), otherwise it changes the stored value. For
 * position, `axis` names the one typed; the other keeps its value there.
 * Before a key with `jump` that key's value is what shows, so it is that key that changes.
 */
export function editValue(c: Clip, t: KeyTarget, value: number, frame: Frames, axis?: "x" | "y"): Clip {
  const typed: KeyValue = t.property === "position" ? { ...positionAt(c, frame), [axis ?? "x"]: value } : value;
  if (keyframesOf(c, t).length === 0) return withBase(c, t, typed);
  return setKeyframe(c, t, typedKey(c, t, frame), typed);
}

/**
 * A clip's keys counted from `from` frames after its old start: a start trim or the right half of a split. Every key
 * is kept, also one that ends up outside the clip, which still shapes the values inside it (the contract's timing).
 */
export const shiftKeyframes = (c: Clip, from: Frames): Clip["keyframes"] =>
  c.keyframes?.map((track) => ({ ...track, keys: (track.keys as AnyKey[]).map((k) => ({ ...k, at: k.at - from })) }) as KeyTrack);

/** Linear amplitude for decibels. */
export const dbToGain = (db: number) => Math.pow(10, db / 20);

/**
 * Where a key at `from` may be retimed to. A key on the clip stays on it. A key kept outside after a trim moves
 * toward the clip, never further out, and lands on the clip (move_keyframe takes only times from 0 to the clip's
 * length): short of it, it stops at the nearer edge, 0 or the length.
 */
export function retimeRange(c: Clip, from: Frames, to: Frames): Frames {
  if (from < 0) return to <= from ? from : Math.min(Math.max(to, 0), c.duration - 1);
  if (from >= c.duration) return to >= from ? from : Math.max(Math.min(to, c.duration), 0);
  return Math.min(Math.max(to, 0), c.duration - 1);
}

/**
 * Retime a key and keep its value and easing (the contract's move_keyframe). Nothing changes when there is no key
 * at `from`, `to` already has one, or `to` is past what retimeRange allows.
 */
export function moveKeyframe(c: Clip, t: KeyTarget, from: Frames, to: Frames): Clip {
  const all = keyframesOf(c, t);
  const key = all.find((k) => k.at === from);
  if (!key || from === to || all.some((k) => k.at === to) || retimeRange(c, from, to) !== to) return c;
  const keys = all
    .filter((k) => k !== key)
    .concat({ ...key, at: to })
    .sort((a, b) => a.at - b.at);
  return withTrack(c, t, keys);
}

/** Remove every key of a property (the contract's clear_keyframes); its stored value takes over again. */
export const clearKeyframes = (c: Clip, t: KeyTarget): Clip => (keyframesOf(c, t).length ? withTrack(c, t, []) : c);
