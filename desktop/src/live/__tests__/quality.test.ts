import { beforeEach, describe, expect, it } from "vitest";
import { Pace, previewQuality, reloadPreviewQuality, setPreviewQuality } from "../quality";

/** Plays for `seconds` at 30 frames a second, with a new picture for so many of them. Where it is drawn at then, and when it changed. */
function play(pace: Pace, from: number, seconds: number, keeps: (at: ReturnType<() => Pace["quality"]>) => number) {
  const changes: number[] = [];
  let owed = 0;
  for (let i = 0; i < seconds * 30; i++) {
    const now = from + (i * 1000) / 30;
    owed += keeps(pace.quality);
    const picture = owed >= 1;
    if (picture) owed -= 1;
    if (pace.saw(now, picture)) changes.push(Math.round((now - from) / 1000));
  }
  return changes;
}

describe("Auto", () => {
  const fresh = () => {
    const pace = new Pace();
    pace.begins(0);
    return pace;
  };

  it("stays at full while the preview keeps up", () => {
    const pace = fresh();
    expect(play(pace, 0, 60, () => 1)).toEqual([]);
    expect(pace.quality).toBe("full");
  });

  it("goes down after two seconds in which it was behind, step by step", () => {
    const far = fresh();
    expect(play(far, 0, 3, () => 0.2)).toEqual([3]);
    expect(far.quality).toBe("half");
    play(far, 3000, 3, () => 0.2);
    expect(far.quality).toBe("quarter");
    // There is nothing below it.
    expect(play(far, 6000, 5, () => 0.2)).toEqual([]);
    const little = fresh();
    expect(play(little, 0, 5, (q) => (q === "full" ? 0.8 : 1))).toEqual([3]);
  });

  it("does not mind one bad second, a hitch at a cut, nor the first pictures after a start", () => {
    const pace = fresh();
    play(pace, 0, 3, () => 1);
    play(pace, 3000, 1, () => 0.8);
    expect(play(pace, 4000, 3, () => 1)).toEqual([]);
    // Nothing at all for 0.7 s.
    expect(play(pace, 7000, 0.7, () => 0)).toEqual([]);
    expect(play(pace, 7700, 1.3, () => 1)).toEqual([]);
    pace.begins(9000);
    expect(play(pace, 9000, 0.7, () => 0)).toEqual([]);
    expect(play(pace, 9700, 5, () => 1)).toEqual([]);
  });

  it("goes up again when there is room", () => {
    const pace = fresh();
    play(pace, 0, 3, () => 0.2);
    expect(play(pace, 3000, 20, () => 1)).toHaveLength(1);
    expect(pace.quality).toBe("full");
  });

  it("tries a larger picture less and less often where it was too much", () => {
    const pace = fresh();
    const changes = play(pace, 0, 600, (q) => (q === "full" ? 0.3 : 1));
    const tries = changes.filter((_, i) => i % 2 === 1);
    // Ten minutes of a film that is too much for full: a handful of tries, each time after twice as long.
    expect(tries.length).toBeLessThanOrEqual(6);
    const waits = tries.map((t, i) => t - changes[2 * i]!);
    waits.slice(1).forEach((w, i) => expect(w).toBeGreaterThan(1.7 * waits[i]!));
  });
});

describe("the choice", () => {
  beforeEach(() => {
    localStorage.clear();
    reloadPreviewQuality();
  });

  it("is Auto at first, and kept on this computer", () => {
    expect(previewQuality()).toBe("auto");
    setPreviewQuality("half");
    reloadPreviewQuality();
    expect(previewQuality()).toBe("half");
    localStorage.setItem("tomada.previewQuality", "something else");
    reloadPreviewQuality();
    expect(previewQuality()).toBe("auto");
  });
});
