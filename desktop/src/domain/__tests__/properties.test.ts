import { describe, expect, it } from "vitest";
import { demoProject } from "../../adapter/fixtures";
import { duckingAt, duckUnavailable } from "../ducking";
import { applyEdit } from "../edits";
import { boxSize, keyframeAt, transformOf, valueAt } from "../properties";
import type { Clip, Sequence } from "../types";

const seq = () => demoProject().sequence;
const clip = (s: Sequence, id: string) => s.clips.find((c) => c.id === id)!;
const run = (s: Sequence, op: Parameters<typeof applyEdit>[1]) => applyEdit(s, op, () => Number.MAX_SAFE_INTEGER);

describe("clip properties", () => {
  it("reads defaults until a value is set, and patches merge", () => {
    let s = seq();
    expect(transformOf(clip(s, "c-product"))).toEqual({ x: 0, y: 0, scale: 100, rotation: 0, opacity: 100 });
    s = run(s, { type: "props", clipIds: ["c-product"], patch: { transform: { x: 520, scale: 38 } } });
    s = run(s, { type: "props", clipIds: ["c-product"], patch: { transform: { y: -10 } } });
    expect(transformOf(clip(s, "c-product"))).toMatchObject({ x: 520, y: -10, scale: 38 });
  });

  it("skips clips on locked tracks", () => {
    let s = run(seq(), { type: "track", trackId: "t-v2", patch: { locked: true } });
    s = run(s, { type: "props", clipIds: ["c-product"], patch: { transform: { x: 5 } } });
    expect(transformOf(clip(s, "c-product")).x).toBe(0);
  });

  it("interpolates keyframes with incoming easing and holds outside them", () => {
    // Scale 30 % at 0:12 and 38 % at 0:16 on a clip starting at 0:12.
    let s = run(seq(), { type: "keyframe", clipId: "c-product", prop: "scale", at: 0, set: { value: 30, easing: "linear" } });
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "scale", at: 120, set: { value: 38, easing: "linear" } });
    const c = clip(s, "c-product");
    expect(valueAt(c, "scale", 300)).toBe(30);
    expect(valueAt(c, "scale", 420)).toBe(34);
    expect(valueAt(c, "scale", 590)).toBe(38);
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "scale", at: 120, set: { value: 38, easing: "smooth" } });
    expect(valueAt(clip(s, "c-product"), "scale", 390)).toBeCloseTo(30 + 8 * (0.25 * 0.25 * (3 - 0.5)), 6);
    expect(keyframeAt(clip(s, "c-product"), "scale", 480)?.value).toBe(38);
  });

  it("typing on an animated property sets a keyframe at the playhead", () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", prop: "scale", at: 0, set: { value: 30 } });
    s = run(s, { type: "value", clipIds: ["c-product"], prop: "scale", value: 45, frame: 400 });
    expect(clip(s, "c-product").keyframes!.scale!.map((k) => [k.at, k.value])).toEqual([
      [0, 30],
      [40, 45],
    ]);
    // Not animated: the stored value changes.
    s = run(s, { type: "value", clipIds: ["c-product"], prop: "rotation", value: 12, frame: 400 });
    expect(transformOf(clip(s, "c-product")).rotation).toBe(12);
  });

  it("removing the last keyframe keeps its value; reset clears values and keyframes", () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", prop: "opacity", at: 10, set: { value: 40 } });
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "opacity", at: 10, remove: true });
    expect(clip(s, "c-product").keyframes).toBeUndefined();
    expect(transformOf(clip(s, "c-product")).opacity).toBe(40);
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "scale", at: 0, set: { value: 30 } });
    s = run(s, { type: "reset", clipIds: ["c-product"], section: "transform" });
    expect(clip(s, "c-product").transform).toBeUndefined();
    expect(clip(s, "c-product").keyframes).toBeUndefined();
  });

  it("clamps values to their range", () => {
    const s = run(seq(), { type: "value", clipIds: ["c-product"], prop: "opacity", value: 140, frame: 360 });
    expect(transformOf(clip(s, "c-product")).opacity).toBe(100);
  });

  it("sizes a 16:9 clip like the design (38 % of 1920 × 1080)", () => {
    expect(boxSize({ width: 1920, height: 1080, backdrop: "#000000" }, { width: 1280, height: 720 }, 38)).toEqual({ width: 730, height: 410 });
  });

  it("changes the project frame", () => {
    const s = run(seq(), { type: "frame", patch: { backdrop: "#112233" } });
    expect(s.frame).toEqual({ width: 1920, height: 1080, backdrop: "#112233" });
  });
});

describe("lower music during this clip", () => {
  const withMusic = (): Sequence => {
    const s = seq();
    return {
      ...s,
      tracks: [...s.tracks, { id: "t-a2", ref: "A2", role: "music", initialRole: "music", hidden: false, muted: false, locked: false, soloed: false, color: null }],
      clips: [
        ...s.clips.map((c): Clip => (c.id === "c-interview-a" ? { ...c, sound: { duck: { on: true, depthDb: -12 } } } : c)),
        { id: "c-music", trackId: "t-a2", assetId: "m-music", start: 0, sourceIn: 0, duration: 900 },
      ],
    };
  };

  it("is unavailable, with a reason, when no other track is set to Music", () => {
    const s = seq();
    expect(duckUnavailable(s, clip(s, "c-interview-a"))).toMatch(/No other track is set to Music/);
    expect(duckUnavailable(withMusic(), clip(withMusic(), "c-interview-a"))).toBeNull();
  });

  it("lowers only Music tracks, only while the clip plays", () => {
    const s = withMusic();
    expect(duckingAt(s, 300)).toEqual(new Map([["t-a2", -12]]));
    expect(duckingAt(s, 30)).toEqual(new Map());
  });

  it("other dialogue clips don't trigger it: it's per clip, not per role", () => {
    const s = withMusic();
    const other = run(s, { type: "props", clipIds: ["c-interview-a"], patch: { sound: { duck: { on: false } } } });
    expect(duckingAt(other, 300)).toEqual(new Map());
  });

  it("respects mute and solo on both sides", () => {
    const s = withMusic();
    expect(duckingAt(run(s, { type: "track", trackId: "t-a1", patch: { muted: true } }), 300)).toEqual(new Map());
    expect(duckingAt(run(s, { type: "track", trackId: "t-a2", patch: { soloed: true } }), 300)).toEqual(new Map());
    expect(duckingAt(run(s, { type: "track", trackId: "t-a1", patch: { soloed: true } }), 300)).toEqual(new Map());
  });
});

describe("keyframes follow split and trim", () => {
  // product.mp4 starts at 360 (0:12) for 240 frames; scale 30 % at 0 and 38 % at +120, linear.
  const animated = () => {
    let s = run(seq(), { type: "keyframe", clipId: "c-product", prop: "scale", at: 0, set: { value: 30, easing: "linear" } });
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "scale", at: 120, set: { value: 38, easing: "linear" } });
    return s;
  };
  const values = (s: Sequence, frames: number[]) =>
    frames.map((f) => {
      const c = s.clips.find((x) => x.assetId === "m-product" && f >= x.start && f < x.start + x.duration)!;
      return valueAt(c, "scale", f);
    });
  const frames = [360, 400, 419, 420, 421, 450, 480, 599];

  it("a split mid-animation looks the same on both sides", () => {
    const before = values(animated(), frames);
    const s = run(animated(), { type: "split", clipIds: ["c-product"], at: 420 });
    expect(values(s, frames).map((v) => +v.toFixed(6))).toEqual(before.map((v) => +v.toFixed(6)));
    for (const c of s.clips.filter((x) => x.assetId === "m-product"))
      for (const k of c.keyframes!.scale!) expect(k.at >= 0 && k.at < c.duration).toBe(true);
  });

  it("trimming the start keeps keys on the same pictures", () => {
    const before = values(animated(), [420, 480, 599]);
    const s = run(animated(), { type: "trim", clipId: "c-product", edge: "start", delta: 60 });
    expect(values(s, [420, 480, 599])).toEqual(before);
    expect(clip(s, "c-product").keyframes!.scale![0]).toMatchObject({ at: 0, value: 34 });
  });

  it("extending the start shifts keys later", () => {
    let s = run(seq(), { type: "trim", clipId: "c-product", edge: "start", delta: 60 });
    s = run(s, { type: "keyframe", clipId: "c-product", prop: "scale", at: 0, set: { value: 30 } });
    s = run(s, { type: "trim", clipId: "c-product", edge: "start", delta: -30 });
    expect(clip(s, "c-product").keyframes!.scale![0]!.at).toBe(30);
  });

  it("shortening the end drops keys past it but keeps the value at the new end", () => {
    const before = values(animated(), [400, 419]);
    const s = run(animated(), { type: "trim", clipId: "c-product", edge: "end", delta: -180 });
    expect(values(s, [400, 419])).toEqual(before);
    expect(clip(s, "c-product").keyframes!.scale!.every((k) => k.at < 60)).toBe(true);
  });
});

