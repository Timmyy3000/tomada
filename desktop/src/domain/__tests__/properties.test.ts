import { describe, expect, it } from "vitest";
import { demoProject } from "../../adapter/fixtures";
import { applyEdit } from "../edits";
import { boxSize, covers, framedSize, keyframeAt, keyframesOf, placedAt, transformOf, valueAt } from "../properties";
import type { Sequence } from "../types";

const seq = () => demoProject().sequence;
const clip = (s: Sequence, id: string) => s.clips.find((c) => c.id === id)!;
const run = (s: Sequence, op: Parameters<typeof applyEdit>[1]) => applyEdit(s, op, () => Number.MAX_SAFE_INTEGER);

describe("clip properties", () => {
  it("reads defaults until a value is set, and patches merge", () => {
    let s = seq();
    expect(transformOf(clip(s, "c-street"))).toEqual({ x: 0, y: 0, scale: 100, rotation: 0, opacity: 100 });
    s = run(s, { type: "props", clipIds: ["c-street"], patch: { transform: { x: 520, scale: 38 } } });
    s = run(s, { type: "props", clipIds: ["c-street"], patch: { transform: { y: -10 } } });
    expect(transformOf(clip(s, "c-street"))).toMatchObject({ x: 520, y: -10, scale: 38 });
  });

  it("skips clips on locked tracks", () => {
    let s = run(seq(), { type: "track", trackId: "t-v2", patch: { locked: true } });
    s = run(s, { type: "props", clipIds: ["c-product"], patch: { transform: { x: 5 } } });
    expect(transformOf(clip(s, "c-product")).x).toBe(520);
  });

  it("interpolates keyframes with incoming easing and holds outside them", () => {
    // Scale 30 % at 0:12 and 38 % at 0:16 on a clip starting at 0:12.
    let s = run(seq(), { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 0, set: { value: 30, ease: "linear" } });
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 120, set: { value: 38, ease: "linear" } });
    const c = clip(s, "c-product");
    expect(valueAt(c, { property: "scale" }, 300)).toBe(30);
    expect(valueAt(c, { property: "scale" }, 420)).toBe(34);
    expect(valueAt(c, { property: "scale" }, 590)).toBe(38);
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 120, set: { value: 38, ease: "smooth" } });
    expect(valueAt(clip(s, "c-product"), { property: "scale" }, 390)).toBeCloseTo(30 + 8 * (0.25 * 0.25 * (3 - 0.5)), 6);
    expect(keyframeAt(clip(s, "c-product"), { property: "scale" }, 480)?.value).toBe(38);
  });

  it("typing on an animated property sets a keyframe at the playhead", () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 0, set: { value: 30 } });
    s = run(s, { type: "value", clipIds: ["c-product"], target: { property: "scale" }, value: 45, frame: 400 });
    expect(keyframesOf(clip(s, "c-product"), { property: "scale" }).map((k) => [k.at, k.value])).toEqual([
      [0, 30],
      [40, 45],
    ]);
    // Not animated: the stored value changes.
    s = run(s, { type: "value", clipIds: ["c-product"], target: { property: "rotation" }, value: 12, frame: 400 });
    expect(transformOf(clip(s, "c-product")).rotation).toBe(12);
  });

  it("removing the last keyframe brings the static value back (the contract); reset clears values and keyframes", () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", target: { property: "opacity" }, at: 10, set: { value: 40 } });
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "opacity" }, at: 10, remove: true });
    expect(clip(s, "c-product").keyframes).toBeUndefined();
    expect(transformOf(clip(s, "c-product")).opacity).toBe(100);
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 0, set: { value: 30 } });
    s = run(s, { type: "reset", clipIds: ["c-product"], section: "transform" });
    expect(clip(s, "c-product").transform).toBeUndefined();
    expect(clip(s, "c-product").keyframes).toBeUndefined();
  });

  it("clamps values to their range", () => {
    const s = run(seq(), { type: "value", clipIds: ["c-product"], target: { property: "opacity" }, value: 140, frame: 360 });
    expect(transformOf(clip(s, "c-product")).opacity).toBe(100);
  });

  it("sizes a 16:9 clip like the design (38 % of 1920 × 1080)", () => {
    expect(boxSize({ width: 1920, height: 1080, backdrop: "#000000" }, { width: 1280, height: 720 }, 38)).toEqual({ width: 730, height: 410 });
  });

  it("frames a picture like the engine's Framing::size: stretch by default, fit and fill by one factor", () => {
    const hd = { width: 1920, height: 1080 };
    const sd = { width: 640, height: 480 };
    expect(framedSize(hd, sd, "stretch")).toEqual(hd);
    expect(framedSize(hd, sd, "fit")).toEqual({ width: 1440, height: 1080 });
    expect(framedSize(hd, sd, "fill")).toEqual({ width: 1920, height: 1440 });
    // The frame's own shape is the frame exactly, whatever the framing.
    expect(framedSize(hd, { width: 1280, height: 720 }, "fit")).toEqual(hd);
  });

  it("places a picture as the engine does, and only an untransformed picture over the whole frame covers it", () => {
    const hd = { width: 1920, height: 1080 };
    const base = { id: "c", trackId: "V1", assetId: "m", start: 0, sourceIn: 0, duration: 30 };
    const sd = { width: 640, height: 480 };
    const inset = placedAt(hd, { ...base, framing: "fit", transform: { x: 480, y: -240, scale: 25 } }, sd, 0);
    expect(inset).toEqual({ left: 720, top: -240, width: 1440, height: 1080, x: 480, y: -240, scale: 0.25, rotation: 0, opacity: 1 });
    expect(covers(hd, inset)).toBe(false);
    expect(covers(hd, placedAt(hd, base, sd, 0))).toBe(true); // stretch
    expect(covers(hd, placedAt(hd, { ...base, framing: "fill" }, sd, 0))).toBe(true);
    expect(covers(hd, placedAt(hd, { ...base, framing: "fit" }, sd, 0))).toBe(false); // bars show the track below
    expect(covers(hd, placedAt(hd, { ...base, transform: { opacity: 50 } }, sd, 0))).toBe(false);
  });

  it("changes the project frame", () => {
    const s = run(seq(), { type: "frame", patch: { backdrop: "#112233" } });
    expect(s.frame).toEqual({ width: 1920, height: 1080, backdrop: "#112233" });
  });
});

describe("keyframes follow split and trim", () => {
  // product.mp4 starts at 360 (0:12) for 240 frames; scale 30 % at 0 and 38 % at +120, linear.
  const animated = () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 0, set: { value: 30, ease: "linear" } });
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 120, set: { value: 38, ease: "linear" } });
    return s;
  };
  const values = (s: Sequence, frames: number[]) =>
    frames.map((f) => {
      const c = s.clips.find((x) => x.assetId === "m-product" && f >= x.start && f < x.start + x.duration)!;
      return valueAt(c, { property: "scale" }, f);
    });
  const frames = [360, 400, 419, 420, 421, 450, 480, 599];

  it("a split mid-animation looks the same on both sides, each half keeping every key", () => {
    const before = values(animated(), frames);
    const s = run(animated(), { type: "split", clipIds: ["c-product"], at: 420 });
    expect(values(s, frames).map((v) => +v.toFixed(6))).toEqual(before.map((v) => +v.toFixed(6)));
    const halves = s.clips.filter((x) => x.assetId === "m-product").map((c) => keyframesOf(c, { property: "scale" }).map((k) => k.at));
    expect(halves).toEqual([
      [0, 120],
      [-60, 60],
    ]);
  });

  it("trimming the start keeps keys on the same pictures", () => {
    const before = values(animated(), [420, 480, 599]);
    const s = run(animated(), { type: "trim", clipId: "c-product", edge: "start", delta: 60 });
    expect(values(s, [420, 480, 599])).toEqual(before);
    // The first key is kept outside the clip, on its picture.
    expect(keyframesOf(clip(s, "c-product"), { property: "scale" })[0]).toMatchObject({ at: -60, value: 30 });
  });

  it("extending the start shifts keys later", () => {
    let s = run(seq(), { type: "trim", clipId: "c-product", edge: "start", delta: 60 });
    s = run(s, { type: "keyframe", clipId: "c-product", target: { property: "scale" }, at: 0, set: { value: 30 } });
    s = run(s, { type: "trim", clipId: "c-product", edge: "start", delta: -30 });
    expect(keyframesOf(clip(s, "c-product"), { property: "scale" })[0]!.at).toBe(30);
  });

  it("shortening the end keeps the keys past it, so the values up to the new end stay", () => {
    const before = values(animated(), [400, 419]);
    const s = run(animated(), { type: "trim", clipId: "c-product", edge: "end", delta: -180 });
    expect(values(s, [400, 419])).toEqual(before);
    expect(keyframesOf(clip(s, "c-product"), { property: "scale" }).map((k) => k.at)).toEqual([0, 120]);
  });
});


describe("keyframes in the contract's shape (docs/effects-keyframes-transitions.md)", () => {
  const seq = (): Sequence => ({
    ...demoProject().sequence,
    clips: [{ id: "c", trackId: "t-v2", assetId: "m-product", start: 0, sourceIn: 0, duration: 300, effects: [{ id: "fx1", effect: "blur", radius: 12 }] }],
  });
  const c = (s: Sequence) => s.clips[0]!;

  it("stores one track per property, tagged as the contract tags it, with at, value and ease", () => {
    let s = seq();
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 6, set: { value: 30 } });
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "scale" }, at: 126, set: { value: 38, ease: "smooth" } });
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "effect", effect: "fx1", param: "radius" }, at: 36, set: { value: 12 } });
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "position" }, at: 0, set: { value: { x: 120, y: -40 }, ease: "ease_in" } });
    // A new key eases linearly unless told otherwise, as set_keyframe does.
    expect(c(s).keyframes).toEqual([
      { property: "scale", keys: [{ at: 6, value: 30, ease: "linear" }, { at: 126, value: 38, ease: "smooth" }] },
      { property: "effect", effect: "fx1", param: "radius", keys: [{ at: 36, value: 12, ease: "linear" }] },
      { property: "position", keys: [{ at: 0, value: { x: 120, y: -40 }, ease: "ease_in" }] },
    ]);
    // Removing an effect removes its keys, as remove_effect does; clearing the last track drops `keyframes`.
    s = run(s, { type: "removeEffect", clipId: "c", id: "fx1" });
    s = run(s, { type: "clearKeyframes", clipId: "c", target: { property: "scale" } });
    s = run(s, { type: "clearKeyframes", clipId: "c", target: { property: "position" } });
    expect(c(s).keyframes).toBeUndefined();
  });

  it("moves X and Y together along Position's keys, and a typed X keeps Y where it is", () => {
    let s = seq();
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "position" }, at: 0, set: { value: { x: 0, y: 0 } } });
    s = run(s, { type: "keyframe", clipId: "c", target: { property: "position" }, at: 100, set: { value: { x: 100, y: -50 } } });
    expect(placedAt(s.frame, c(s), undefined, 50)).toMatchObject({ x: 50, y: -25 });
    s = run(s, { type: "value", clipIds: ["c"], target: { property: "position" }, axis: "x", value: 80, frame: 50 });
    expect(keyframesOf(c(s), { property: "position" })[1]).toEqual({ at: 50, value: { x: 80, y: -25 }, ease: "linear" });
  });
});
