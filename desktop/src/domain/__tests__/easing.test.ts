import { describe, expect, it } from "vitest";
import { eased } from "../easing";
import { clipDbAt } from "../mix";
import { editValue, keyframesOf, moveKeyframe, removeKeyframe, setKeyframe, valueAt } from "../properties";
import type { Clip, Ease } from "../types";

describe("keyframe easings", () => {
  // The values the engine pins in src/easing.rs.
  it("gives the engine's values", () => {
    expect(eased("back", 0.3)).toBeCloseTo(0.90713226, 8);
    expect(eased("spring", 0.3)).toBeCloseTo(1.13825394, 8);
    expect(eased({ cubic_bezier: [0.25, 0.1, 0.25, 1] }, 0.3)).toBeCloseTo(0.51331516, 8);
    for (const e of ["back", "spring", { cubic_bezier: [0.4, 0, 0.6, 1] }] as Ease[]) expect([eased(e, 0), eased(e, 1)]).toEqual([0, 1]);
  });

  describe("held: hold until the key, jump from the one before", () => {
    const scale = { property: "scale" } as const;
    const clip = (ease: Ease) => ({ id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 80, keyframes: [{ property: "scale", keys: [{ at: 10, value: 50, ease: "linear" }, { at: 40, value: 100, ease }] }] }) as Clip;
    const shown = (c: Clip) => [0, 10, 11, 25, 39, 40, 60].map((f) => valueAt(c, scale, f));

    it("shows what the engine shows, also exactly on the keys", () => {
      expect(shown(clip("hold"))).toEqual([50, 50, 50, 50, 50, 100, 100]);
      expect(shown(clip("jump"))).toEqual([50, 100, 100, 100, 100, 100, 100]);
      // The levels the engine pins in src/audio.rs.
      const keys = [{ at: 0, db: -3, ease: "linear" as Ease }, { at: 0.01, db: -9, ease: "hold" as Ease }, { at: 0.02, db: 0, ease: "jump" as Ease }];
      expect([0, 0.009, 0.01, 0.011, 0.02, 0.03].map((s) => clipDbAt({ gains: [], fadeIn: 0, fadeOut: 0, gainDb: 0, keys }, s))).toEqual([-3, -3, 0, 0, 0, 0]);
    });

    it("stays so when a key is put in, typed, moved or taken out by hand", () => {
      for (const ease of ["hold", "jump"] as const) {
        const c = clip(ease);
        // The diamond: a key with what shows there changes nothing.
        const more = setKeyframe(c, scale, 25, valueAt(c, scale, 25));
        expect(shown(more)).toEqual(shown(c));
        expect(shown(removeKeyframe(more, scale, 25))).toEqual(shown(c));
        // What is typed shows, at once.
        expect(valueAt(editValue(c, scale, 70, 25), scale, 25)).toBe(70);
        expect(keyframesOf(moveKeyframe(c, scale, 40, 50), scale)[1]).toEqual({ at: 50, value: 100, ease });
      }
      expect(shown(editValue(clip("hold"), scale, 70, 25))).toEqual([50, 50, 50, 70, 70, 100, 100]);
      // Before the first key, after the last and on the way to any other nothing is held.
      expect([5, 60].map((at) => keyframesOf(setKeyframe(clip("hold"), scale, at, 1), scale).find((k) => k.at === at)!.ease)).toEqual(["linear", "linear"]);
      expect(keyframesOf(setKeyframe(clip("smooth"), scale, 25, 1), scale)[1]!.ease).toBe("linear");
    });
  });

  it("reads an easing it does not know as linear", () => {
    expect(eased("later" as Ease, 0.25)).toBe(0.25);
    expect(eased({ later: 1 } as unknown as Ease, 0.25)).toBe(0.25);
  });

  it("keeps an overshoot inside the property's range", () => {
    const keys = [
      { at: 0, value: 0, ease: "linear" as Ease },
      { at: 40, value: 100, ease: "spring" as Ease },
    ];
    const clip = { id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 80, keyframes: [{ property: "opacity", keys }] } as Clip;
    expect(valueAt(clip, { property: "opacity" }, 10)).toBe(100);
    expect(valueAt(clip, { property: "opacity" }, 40)).toBe(100);
  });

  it("goes as far as the engine does, past what the sliders reach", () => {
    const at = (property: "scale" | "rotation", to: number, frame: number, ease: Ease = "linear") => {
      const keys = [{ at: 0, value: 0, ease: "linear" as Ease }, { at: 40, value: to, ease }];
      return valueAt({ id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 80, keyframes: [{ property, keys }] } as Clip, { property }, frame);
    };
    expect([at("scale", 4000, 20), at("scale", 2000, 40), at("rotation", 14_400, 20), at("rotation", 7200, 40)]).toEqual([2000, 2000, 7200, 7200]);
    expect(at("scale", 10_000, 10, "spring")).toBe(10_000);
    expect(at("rotation", 36_000, 10, "spring")).toBeGreaterThan(36_000);
  });
});
