import { expect, it } from "vitest";
import { covered, momentPlaces } from "../Moments";
import { rulerSteps } from "../timelineMath";

it("keeps the ruler's times readable however many moments there are", () => {
  for (const [count, ppf] of [[20, 0.4], [100, 0.4], [100, 2]] as const) {
    const moments = Array.from({ length: count }, (_, i) => ({ id: `beat-${i}`, at: Math.round(((i + 0.5) * 3600) / count) }));
    const every = rulerSteps(ppf * 30, 30).major * ppf * 30;
    const places = momentPlaces(moments, ppf, every, 26);
    const hidden = Array.from({ length: Math.floor((3600 * ppf) / every) + 1 }, (_, i) => covered(places, i * every, 26));
    expect(places).toHaveLength(count);
    // Never two times in a row, so at least about half of them stand.
    expect(hidden.some((h, i) => h && hidden[i + 1])).toBe(false);
  }
});

it("names a moment where there is room, and both of two at one time", () => {
  const width = (at: number[]) => momentPlaces(at.map((t, i) => ({ id: `name ${i}`, at: t })), 4).map((p) => p.width > 0);
  expect(width([10, 100])).toEqual([true, true]);
  expect(width([10, 12, 100])).toEqual([false, true, true]);
  expect(width([10, 10])).toEqual([false, true]);
});
