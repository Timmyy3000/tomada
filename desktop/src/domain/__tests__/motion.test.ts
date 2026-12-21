import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import { zoomIn, zoomInEdit } from "../motion";
import { clearKeyframes, keyframesOf, moveKeyframe, radiusTarget, setKeyframe, valueAt } from "../properties";
import type { Clip, Sequence } from "../types";
import { blurFilter } from "../../features/viewer/Viewer";

// The worked clip: product.mp4 at 38%, 0:11.8–0:17.8 (354–534 at 30 fps).
const product: Clip = { id: "p", trackId: "v2", assetId: "m", start: 354, sourceIn: 0, duration: 180, transform: { scale: 38 } };
const seqOf = (...clips: Clip[]) => ({ fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" }, tracks: [{ id: "v2", ref: "V2" }], clips }) as unknown as Sequence;
const clipIn = (seq: Sequence) => seq.clips[0]!;

describe("Zoom in (17E)", () => {
  it("makes the worked example's keys: 30% at 0:12, 38% Smooth at 0:16", () => {
    expect(zoomIn(product, 30)).toEqual([
      { at: 6, value: 30, ease: "linear" },
      { at: 126, value: 38, ease: "smooth" },
    ]);
    expect(valueAt(setKeyframe(setKeyframe(product, { property: "scale" }, 6, 30, "linear"), { property: "scale" }, 126, 38, "smooth"), { property: "scale" }, 354 + 66)).toBe(34);
  });

  it("fits a short clip, and gives up on one too short for two keys", () => {
    expect(zoomIn({ ...product, duration: 60 }, 30)).toEqual([
      { at: 6, value: 30, ease: "linear" },
      { at: 53, value: 38, ease: "smooth" },
    ]);
    expect(zoomIn({ ...product, duration: 13 }, 30)).toBeNull();
  });

  it("is one edit; replacing clears Scale only, and other properties keep their keys", () => {
    const animated = setKeyframe(setKeyframe(setKeyframe(product, { property: "scale" }, 0, 50), { property: "scale" }, 90, 60), { property: "opacity" }, 30, 40);
    const op = zoomInEdit(animated, zoomIn(animated, 30)!);
    expect(op).toMatchObject({ type: "batch", ops: [{ type: "clearKeyframes", target: { property: "scale" } }, { type: "keyframe" }, { type: "keyframe" }] });
    const after = clipIn(applyEdit(seqOf(animated), op, () => Infinity));
    expect(keyframesOf(after, { property: "scale" })).toEqual([
      { at: 6, value: 30, ease: "linear" },
      { at: 126, value: 38, ease: "smooth" },
    ]);
    expect(keyframesOf(after, { property: "opacity" })).toEqual(keyframesOf(animated, { property: "opacity" }));
    expect(zoomInEdit(product, zoomIn(product, 30)!)).toMatchObject({ ops: [{ type: "keyframe" }, { type: "keyframe" }] });
  });
});

describe("keyframe ops on the contract (17F–H)", () => {
  const keyed = setKeyframe(setKeyframe(product, { property: "scale" }, 6, 30, "linear"), { property: "scale" }, 126, 38, "smooth");

  it("retimes a key and keeps its value and easing (0:16 → 0:15, still 38%)", () => {
    const moved = clipIn(applyEdit(seqOf(keyed), { type: "moveKeyframe", clipId: "p", target: { property: "scale" }, from: 126, to: 96 }, () => Infinity));
    expect(keyframesOf(moved, { property: "scale" })).toEqual([
      { at: 6, value: 30, ease: "linear" },
      { at: 96, value: 38, ease: "smooth" },
    ]);
  });

  it("refuses a move onto another key, out of the clip, or from where there is none", () => {
    expect(moveKeyframe(keyed, { property: "scale" }, 126, 6)).toBe(keyed);
    expect(moveKeyframe(keyed, { property: "scale" }, 126, 180)).toBe(keyed);
    expect(moveKeyframe(keyed, { property: "scale" }, 126, -1)).toBe(keyed);
    expect(moveKeyframe(keyed, { property: "scale" }, 50, 60)).toBe(keyed);
  });

  it("clears one property's keys and leaves its stored value", () => {
    const cleared = clearKeyframes(keyed, { property: "scale" });
    expect(cleared.keyframes).toBeUndefined();
    expect(valueAt(cleared, { property: "scale" }, 400)).toBe(38);
    expect(clearKeyframes(product, { property: "scale" })).toBe(product);
  });

  it("keys a Blur radius as fx:<id>, draws it at the frame, and drops the keys with the effect", () => {
    const blurred = { ...product, effects: [{ id: "fx1", effect: "blur" as const, radius: 12 }] };
    const seq = seqOf(blurred);
    const k1 = applyEdit(seq, { type: "keyframe", clipId: "p", target: radiusTarget("fx1"), at: 36, set: { value: 0, ease: "linear" } }, () => Infinity);
    const k2 = applyEdit(k1, { type: "keyframe", clipId: "p", target: radiusTarget("fx1"), at: 156, set: { value: 24, ease: "linear" } }, () => Infinity);
    const c = clipIn(k2);
    expect(valueAt(c, radiusTarget("fx1"), 354 + 96)).toBe(12);
    expect(blurFilter(c, k2, null, 354 + 36)).toBeUndefined();
    expect(blurFilter(c, k2, null, 354 + 156)).toBe(`blur(calc(${24 / 3 / 1920} * 100cqw))`);
    // A key for an effect the clip doesn't have changes nothing; removing the effect takes its keys.
    expect(applyEdit(seq, { type: "keyframe", clipId: "p", target: radiusTarget("nope"), at: 36, set: { value: 5 } }, () => Infinity)).toEqual(seq);
    expect(clipIn(applyEdit(k2, { type: "removeEffect", clipId: "p", id: "fx1" }, () => Infinity)).keyframes).toBeUndefined();
  });
});
