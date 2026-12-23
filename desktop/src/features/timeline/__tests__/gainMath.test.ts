import { describe, expect, it } from "vitest";
import type { ClipLevels, LevelChange } from "../../../domain/mix";
import { dbOfT, gainPoints, gainY, limitChange, tOfDb } from "../gainMath";

const lv = (gainDb: number, gains: LevelChange[] = []): ClipLevels => ({ gains, fadeIn: 0, fadeOut: 0, gainDb });
const change = (offset: number, duration: number, gainDb: number, ramp = 0, id = "g"): LevelChange => ({ id, offset, duration, gainDb, ramp });

describe("10D clip volume geometry (UX anchors)", () => {
  it("puts each anchor where UX does, with the spec's worked y values", () => {
    expect([-60, -12, -6, 0, 6, 12, 24].map(tOfDb)).toEqual([1, 0.88, 0.76, 0.59, 0.27, 0.12, 0]);
    // A labelled 36 px lane: top 16, bottom 34. An 84 px lane: top 16, bottom 82.
    expect(gainY(0, 16, 34)).toBeCloseTo(26.62, 2);
    expect(gainY(6, 16, 34)).toBeCloseTo(20.86, 2);
    expect(gainY(0, 16, 82)).toBeCloseTo(54.94, 2);
    expect(gainY(6, 16, 82)).toBeCloseTo(33.82, 2);
    // Only the drawing is clamped at the ends.
    expect([tOfDb(-90), tOfDb(30)]).toEqual([1, 0]);
  });

  it("inverts the same segments for a drag", () => {
    for (const db of [-60, -37.5, -12, -9, -6, -1.5, 0, 3, 6, 9, 12, 18, 24]) expect(dbOfT(tOfDb(db))).toBeCloseTo(db, 9);
    expect([dbOfT(1.2), dbOfT(-0.1)]).toEqual([-60, 24]);
  });

  it("draws a change at clip + change dB: a −4 dB clip lifted by +6 draws at +2", () => {
    const pts = gainPoints(lv(-4, [change(1, 2, 6)]), 5);
    expect(pts).toEqual([
      [0, -4],
      [1, -4],
      [1, 2], // zero ramp: a vertical step
      [3, 2],
      [3, -4],
      [5, -4],
    ]);
  });

  it("follows the engine's ramps, straight lines of amplitude, not of dB", () => {
    const pts = gainPoints(lv(0, [change(1, 2, 6, 0.4)]), 5);
    // Halfway up the 0.4 s ramp the weight is 0.5: amplitude 1 + (2 − 1) × 0.5, not 3 dB.
    const mid = pts.find(([s]) => Math.abs(s - 1.2) < 1e-9)!;
    expect(mid[1]).toBeCloseTo(20 * Math.log10(1 + (10 ** (6 / 20) - 1) * 0.5), 9);
    expect(pts.find(([s]) => Math.abs(s - 1.4) < 1e-9)![1]).toBeCloseTo(6, 9);
    expect(pts.find(([s]) => Math.abs(s - 2.6) < 1e-9)![1]).toBeCloseTo(6, 9);
    expect(pts.at(-2)).toEqual([3, 0]);
  });

  it("draws the course of level keys, with a level change on top of it", () => {
    const keys = [{ at: 1, db: -10, ease: "linear" as const }, { at: 3, db: 0, ease: "linear" as const }];
    const lv = { fadeIn: 0, fadeOut: 0, gainDb: 6, keys, gains: [{ id: "g", offset: 1.5, duration: 1, gainDb: -6, ramp: 0 }] };
    const pts = gainPoints(lv, 5);
    expect(pts[0]).toEqual([0, -10]);
    expect(pts.at(-1)).toEqual([5, 0]);
    expect(pts.map(([s]) => s)).toEqual([...pts.map(([s]) => s)].sort((a, b) => a - b));
    const on = (s: number) => pts.filter(([x]) => Math.abs(x - s) < 1e-9).map(([, db]) => +db.toFixed(6));
    expect(on(2)).toEqual([-11]);
    expect(new Set(on(1.5))).toEqual(new Set([-7.5, -13.5]));
    expect(on(3)).toEqual([0]);
  });

  it("keeps a dragged edge inside the clip, clear of its neighbours and at least twice the ramp; ramps up to half", () => {
    const g = change(2, 2, 6, 0.5);
    const others = [change(0, 1, -3, 0, "a"), change(5, 1, 3, 0, "b")];
    expect(limitChange(g, "start", 0.2, others, 8)).toMatchObject({ offset: 1, duration: 3 }); // stops at a's end
    expect(limitChange(g, "start", 3.5, others, 8)).toMatchObject({ offset: 3, duration: 1 }); // end − 2 × ramp
    expect(limitChange(g, "end", 7, others, 8)).toMatchObject({ offset: 2, duration: 3 }); // stops at b's start
    expect(limitChange(g, "end", 2.2, others, 8)).toMatchObject({ duration: 1 }); // offset + 2 × ramp
    expect(limitChange(g, "end", 20, [], 8)).toMatchObject({ duration: 6 }); // the clip's end
    expect(limitChange(g, "ramp", 5, others, 8).ramp).toBe(1);
    expect(limitChange(g, "ramp", -1, others, 8).ramp).toBe(0);
    // The other changes are never touched.
    expect(others).toEqual([change(0, 1, -3, 0, "a"), change(5, 1, 3, 0, "b")]);
  });
});
