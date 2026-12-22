import { describe, expect, it } from "vitest";
import { eased } from "../easing";
import { valueAt } from "../properties";
import type { Clip, Ease } from "../types";

describe("keyframe easings", () => {
  // The values the engine pins in src/easing.rs.
  it("gives the engine's values", () => {
    expect(eased("back", 0.3)).toBeCloseTo(0.90713226, 8);
    expect(eased("spring", 0.3)).toBeCloseTo(1.13825394, 8);
    expect(eased({ cubic_bezier: [0.25, 0.1, 0.25, 1] }, 0.3)).toBeCloseTo(0.51331516, 8);
    for (const e of ["back", "spring", { cubic_bezier: [0.4, 0, 0.6, 1] }] as Ease[]) expect([eased(e, 0), eased(e, 1)]).toEqual([0, 1]);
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
