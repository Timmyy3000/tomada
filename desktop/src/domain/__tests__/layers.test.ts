import { describe, expect, it } from "vitest";
import { barsWith, groupsOf, rowsOf, type Layer } from "../layers";

const text = (id: string, words: string, start: number, end: number, more: Partial<Layer> = {}): Layer => ({ id, kind: "text", words, start, end, x: 0, y: 0, opacity: 100, ...more });
const shape = (id: string, start: number, end: number, more: Partial<Layer> = {}): Layer => ({ id, kind: "vector", start, end, x: 0, y: 0, opacity: 100, ...more });

/** 0:02–0:04 of the film, in its drawing order. */
const film: Layer[] = [
  shape("intro-scrim-015", 70, 127),
  shape("sam-fill-008", 55, 127),
  shape("sam-frame-009", 52, 127),
  text("sam-name-013", "SAM", 56, 127, { y: 10 }),
  text("sam-role-014", "editor, Studio", 64, 127, { y: 40 }),
  text("line-we-hot-016", "We", 73, 78, { color: "#ff6a4d" }),
  text("line-we-017", "We", 78, 127, { color: "#ffffff" }),
  text("line-are-hot-018", "are", 80, 85, { color: "#ff6a4d" }),
  text("line-are-019", "are", 85, 127, { color: "#ffffff" }),
];

describe("text and graphics on the timeline", () => {
  it("groups a line's words, one bar a word however many layers it is", () => {
    const line = groupsOf(film, 30).at(-1)!;
    expect([line.label, line.start, line.end, line.layers.length]).toEqual(["We are", 73, 127, 4]);
    expect(line.items!.map((i) => [i.label, i.start, i.end, i.layers.length])).toEqual([["We", 73, 127, 2], ["are", 80, 127, 2]]);
    expect(line.items![0]!.colors).toEqual([{ at: 73, color: "#ff6a4d" }, { at: 78, color: "#ffffff" }]);
  });

  it("names a group by what it says, a drawing by its name, and one layer alone opens into nothing", () => {
    const [scrim, sam] = groupsOf(film, 30);
    expect([scrim!.label, scrim!.items]).toEqual(["Intro", undefined]);
    expect(sam!.label).toBe("SAM · editor, Studio");
    expect(sam!.items!.map((i) => i.label)).toEqual(["Frame", "Fill", "SAM", "editor, Studio"]);
  });

  it("shows a drawing made frame by frame as one bar", () => {
    const frames = Array.from({ length: 12 }, (_, i) => [shape(`tag-frame-${i}`, i * 2, i * 2 + 2), shape(`tag-corner-${i}`, i * 2, i * 2 + 2)]).flat();
    expect(groupsOf(frames, 24)[0]!.items!.map((i) => [i.label, i.layers.length, i.start, i.end])).toEqual([["Frame", 12, 0, 24], ["Corner", 12, 0, 24]]);
  });

  it("takes the same name after a pause as another group", () => {
    expect(groupsOf([shape("mark-1", 0, 10), shape("mark-2", 12, 20), shape("mark-3", 90, 99)], 30).map((g) => [g.start, g.end])).toEqual([[0, 20], [90, 99]]);
  });

  it("puts what is drawn over something else on a higher row, and lets the rest share one", () => {
    const later = text("car-a", "a pretty cool car", 200, 240);
    const rows = rowsOf(groupsOf([...film, later], 30), []);
    expect(rows.map((r) => r.bars.map((b) => b.label))).toEqual([["We are"], ["SAM · editor, Studio"], ["Intro", "a pretty cool car"]]);
  });

  it("opens a group into a row for each of its bars", () => {
    const groups = groupsOf(film, 30);
    const key = groups.at(-1)!.key;
    expect(rowsOf(groups, [key]).map((r) => [r.bars[0]!.label, r.inside?.key === key, r.last ?? false]).slice(0, 4)).toEqual([["We are", false, false], ["We", true, false], ["are", true, true], ["SAM · editor, Studio", false, false]]);
    expect(barsWith(groups, "line-are-019")).toMatchObject({ group: { key }, item: { label: "are" } });
    expect(barsWith(groups, "gone")).toBeNull();
  });

  it("takes a thousand layers in a few milliseconds", () => {
    const many = Array.from({ length: 1000 }, (_, i) => shape(`part${i % 40}-shape${i % 7}-${i}`, i * 3, i * 3 + 40));
    const t = performance.now();
    const rows = rowsOf(groupsOf(many, 30), []);
    expect(performance.now() - t).toBeLessThan(100);
    expect(rows.flatMap((r) => r.bars).reduce((n, b) => n + b.layers.length, 0)).toBe(1000);
  });
});
