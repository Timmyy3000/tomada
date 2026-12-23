import { describe, expect, it } from "vitest";
import { applyEdit } from "../edits";
import type { LayerAct } from "../layerEdits";
import type { Sequence } from "../types";
import { barsFor, follow, groupsOf, ownState, pathTo, rowsOf, withGroups, type Layer, type LayerBar, type LayerGroup } from "../layers";

const text = (id: string, words: string, start: number, end: number, more: Partial<Layer> = {}): Layer => ({ id, kind: "text", words, start, end, x: 0, y: 0, opacity: 100, ...more });
const shape = (id: string, start: number, end: number, more: Partial<Layer> = {}): Layer => ({ id, kind: "vector", start, end, x: 0, y: 0, opacity: 100, ...more });

/** 0:02–0:04 of the film, in its drawing order. */
const film: Layer[] = [
  shape("intro-scrim-015", 70, 127),
  shape("sam-fill-008", 55, 127),
  shape("sam-frame-009", 52, 127),
  text("sam-name-013", "SAM", 56, 127, { y: 10 }),
  text("sam-role-014", "editor, Studio", 64, 127, { y: 40 }),
  text("line-we-hot-016", "We", 73, 78, { color: "#ff6a4d", x: 10, y: 90 }),
  text("line-we-017", "We", 78, 127, { color: "#ffffff", x: 10, y: 90 }),
  text("line-are-hot-018", "are", 80, 85, { color: "#ff6a4d", x: 60, y: 90 }),
  text("line-are-019", "are", 85, 127, { color: "#ffffff", x: 60, y: 90 }),
];

describe("text and graphics on the timeline", () => {
  /** As the timeline lists them, the top one first. */
  const labels = (of: LayerBar[] | undefined) => [...(of ?? [])].reverse().map((i) => i.label);

  it("groups a line's words, one bar a word in its two colours, in reading order from the top", () => {
    const line = groupsOf(film, 30).at(-1)!;
    expect([line.label, line.start, line.end, line.layers.length]).toEqual(["We are", 73, 127, 4]);
    expect([...line.items!].reverse().map((i) => [i.label, i.start, i.end, i.layers.length])).toEqual([["We", 73, 127, 2], ["are", 80, 127, 2]]);
    expect(line.items!.at(-1)!.colors).toEqual([{ at: 73, color: "#ff6a4d" }, { at: 78, color: "#ffffff" }]);
  });

  it("names a group by what it says, a drawing by its name, and lists its contents by drawing order", () => {
    const [scrim, sam] = groupsOf(film, 30);
    expect([scrim!.label, scrim!.items]).toEqual(["Intro scrim", undefined]);
    expect(sam!.label).toBe("SAM · editor, Studio");
    // As drawn: the role came last, so it is on top.
    expect(labels(sam!.items)).toEqual(["editor, Studio", "SAM", "Frame", "Fill"]);
  });

  it("merges two layers only when they are one word in two states", () => {
    const say = (words: string[], more: (i: number) => Partial<Layer>) => groupsOf(words.map((w, i) => text(`best-${i}`, w, 10 + i, 90, { x: i * 50, y: 40, ...more(i) })), 30)[0]!;
    const line = say(["the", "best", "of", "the", "best"], () => ({}));
    expect(line.label).toBe("the best of the best");
    expect(labels(line.items)).toEqual(["the", "best", "of", "the", "best"]);
    // The same word again: elsewhere, or in the same place but later.
    expect(groupsOf([text("w-1", "go", 0, 10), text("w-2", "go", 10, 20, { x: 80 })], 30)[0]!.items).toHaveLength(2);
    expect(groupsOf([text("w-1", "go", 0, 10), text("w-2", "go", 14, 20)], 30)[0]!.items).toHaveLength(2);
    expect(groupsOf([text("w-1", "go", 0, 10), text("w-2", "go", 10, 20)], 30)[0]!.items).toBeUndefined();
  });

  it("keeps a bar for each drawing, named or not", () => {
    const three = groupsOf([shape("vector-3-0", 0, 50), shape("vector-3-1", 0, 50), shape("vector-3-2", 0, 50)], 30);
    expect([three.length, three[0]!.items!.length]).toEqual([1, 3]);
    expect(rowsOf(three, [three[0]!.key])).toHaveLength(4);
  });

  it("puts a thing drawn anew at each step under one bar that opens into them all", () => {
    const frames = Array.from({ length: 12 }, (_, i) => [shape(`tag-frame-${i}`, i * 2, i * 2 + 2), shape(`tag-corner-${i}`, i * 2, i * 2 + 2)]).flat();
    const tag = groupsOf(frames, 24)[0]!;
    expect(tag.items!.map((i) => [i.label, i.layers.length, i.start, i.end, i.items!.length, i.steps])).toEqual([["Frame", 12, 0, 24, 12, true], ["Corner", 12, 0, 24, 12, true]]);
    // Its steps don't overlap, so they share a row.
    expect(rowsOf([tag], [tag.key, tag.items![0]!.key]).map((r) => [r.depth, r.bars.length])).toEqual([[0, 1], [1, 1], [1, 1], [2, 12]]);
  });

  /** A chat: its bar, two messages that move up once, a word per beat with its dot, and a title that comes after. */
  const chat: Layer[] = [
    shape("chat-bar", 0, 200),
    text("chat-bar-name", "Studio", 0, 200),
    ...[1, 2].flatMap((n) => [0, 1, 2].flatMap((i) => [shape(`m${n}-bubble-${i}`, n * 40 + i * 20, i === 2 ? 200 : n * 40 + i * 20 + 20, { y: 90 - i * 9 }), text(`m${n}-text-${i}`, `Message ${"one two".split(" ")[n - 1]}`, n * 40 + i * 20, i === 2 ? 200 : n * 40 + i * 20 + 20, { y: 99 - i * 9 })])),
    text("verb-ask", "Ask", 10, 60, { y: 300 }),
    shape("verb-ask-dot", 12, 60),
    text("verb-edit", "Edit", 60, 130, { y: 300 }),
    shape("verb-edit-dot", 62, 130),
    text("wave-title", "later", 150, 200, { y: 300 }),
  ];

  it("puts groups inside a group: a chat holds its messages and what comes on among them, not what comes after", () => {
    const [moment, later] = groupsOf(chat, 30);
    expect([moment!.label, later!.label]).toEqual(["Chat", "later"]);
    expect(labels(moment!.items)).toEqual(["Ask", "Edit", "Message two", "Message one", "Chat bar"]);
    expect(moment!.items!.every((i) => i.items)).toBe(true);
    // Open: what never shows together shares a row, as "Ask" ends before the second message comes.
    const rows = rowsOf([moment!], [moment!.key]);
    expect(rows.map((r) => r.bars.map((b) => b.label))).toEqual([["Chat"], ["Edit"], ["Ask", "Message two"], ["Message one"], ["Chat bar"]]);
    expect(rows[0]!.opened).toEqual([{ bar: moment, rows: 4 }]);
    expect(pathTo([moment!], "m1-text-2").map((b) => b.label)).toEqual(["Chat", "Message one", "Message one", "Message one"]);
  });

  it("lists words that take each other's place in the order they come on, wherever each begins", () => {
    const [line] = groupsOf([text("say-a", "Ask", 0, 10, { x: 836 }), text("say-b", "Suggest", 10, 20, { x: 699 }), text("say-c", "Edit", 20, 30, { x: 833 })], 30);
    expect(labels(line!.items)).toEqual(["Ask", "Suggest", "Edit"]);
  });

  it("takes in what is drawn in the middle of it under another name", () => {
    const [only] = groupsOf([text("wave-a", "dynamic", 0, 50, { x: 0 }), shape("text-box", 5, 50), text("wave-b", "text", 10, 50, { x: 40 })], 30);
    expect([only!.label, only!.items!.length]).toEqual(["dynamic text", 3]);
  });

  it("takes the same name after a pause as another group", () => {
    expect(groupsOf([shape("mark-1", 0, 10), shape("mark-2", 12, 20), shape("mark-3", 90, 99)], 30).map((g) => [g.start, g.end])).toEqual([[0, 20], [90, 99]]);
  });

  it("puts what is drawn over something else on a higher row, and lets the rest share one", () => {
    const later = text("car-a", "a pretty cool car", 200, 240);
    const rows = rowsOf(groupsOf([...film, later], 30), []);
    expect(rows.map((r) => r.bars.map((b) => b.label))).toEqual([["We are"], ["SAM · editor, Studio"], ["Intro scrim", "a pretty cool car"]]);
  });

  it("opens a group into rows of its contents", () => {
    const groups = groupsOf(film, 30);
    const { key } = groups.at(-1)!;
    expect(rowsOf(groups, [key]).map((r) => [r.bars[0]!.label, r.inside?.key === key, r.last ?? false]).slice(0, 4)).toEqual([["We are", false, false], ["We", true, false], ["are", true, true], ["SAM · editor, Studio", false, false]]);
    expect(barsFor(groups, ["line-are-hot-018", "line-are-019"])!.map((b) => b.label)).toEqual(["We are", "are"]);
    expect(barsFor(groups, ["line-are-019"])).toBeNull();
    expect(pathTo(groups, "gone")).toEqual([]);
  });

  it("keeps a group selected and open, with what it has now, when an agent changes it", () => {
    const line = groupsOf(film, 30).at(-1)!;
    const ids = line.layers.map((l) => l.id);
    // Its first word goes, which it was known by, and two more come.
    const after = [...film.filter((l) => !l.id.startsWith("line-we")), text("line-here-20", "here", 90, 127, { x: 120, y: 90 }), text("line-now-21", "now", 95, 127, { x: 180, y: 90 })];
    const now = follow(film, after, 30, ids, [line.key]);
    const same = groupsOf(after, 30).at(-1)!;
    expect(now.selected).toEqual(["line-are-hot-018", "line-are-019", "line-here-20", "line-now-21"]);
    expect([now.open, same.key === line.key]).toEqual([[same.key], false]);
    // One word stays that word; what is gone is no longer selected or open.
    expect(follow(film, after, 30, ["line-are-hot-018", "line-are-019"], []).selected).toEqual(["line-are-hot-018", "line-are-019"]);
    expect(follow(film, film.slice(0, 3), 30, ids, [line.key])).toEqual({ selected: [], open: [], key: null });
    // Back by Undo.
    expect(follow(after, film, 30, now.selected, now.open)).toEqual({ selected: ids, open: [line.key], key: line.key });
  });

  it("takes a thousand layers in no time worth noticing", () => {
    const many = Array.from({ length: 1000 }, (_, i) => shape(`part${i % 40}-shape${i % 7}-${i}`, i * 3, i * 3 + 40));
    const t = performance.now();
    const rows = rowsOf(groupsOf(many, 30), []);
    expect(performance.now() - t).toBeLessThan(500);
    expect(rows.flatMap((r) => r.bars).reduce((n, b) => n + b.layers.length, 0)).toBe(1000);
  });
});

describe("groups the project has", () => {
  // A page with a card in it, drawn with something of no group in between; and a line that is only named alike.
  const page: Layer[] = [
    shape("rule-1", 10, 90, { group: "page" }),
    text("line-we-1", "We", 20, 60),
    text("card-title", "Results", 30, 80, { group: "page/card", y: 10 }),
    shape("card-back", 30, 80, { group: "page/card" }),
    text("line-are-2", "are", 25, 60, { x: 50 }),
    text("page-note", "alone", 95, 99),
  ];

  it("are the timeline's groups, one in the other, and names say it only for layers in none", () => {
    const groups = groupsOf(page, 30);
    expect(groups.map((g) => [g.label, g.group, g.layers.map((l) => l.id)])).toEqual([
      ["page", "page", ["rule-1", "card-title", "card-back"]],
      ["We are", undefined, ["line-we-1", "line-are-2"]],
      ["alone", undefined, ["page-note"]],
    ]);
    expect(groups[0]!.items!.map((i) => [i.label, i.group, i.items?.map((x) => x.label)])).toEqual([["Rule", undefined, undefined], ["card", "page/card", ["Results", "Card back"]]]);
    expect([groups[0]!.start, groups[0]!.end]).toEqual([10, 90]);
  });

  it("open in place, and stay open when their layers change", () => {
    const groups = groupsOf(page, 30);
    const rows = rowsOf(groups, ["stored:page", "stored:page/card"]);
    expect(rows.map((r) => [r.depth, r.bars.map((b) => b.label)])).toContainEqual([2, ["Results"]]);
    const later = page.map((l) => (l.id === "rule-1" ? { ...l, start: 15 } : l)).filter((l) => l.id !== "card-back");
    expect(follow(page, later, 30, [], ["stored:page"]).open).toEqual(["stored:page"]);
  });

  it("hold one layer as well as many", () => {
    expect(groupsOf([text("t", "Hi", 0, 9, { group: "solo" })], 30)[0]).toMatchObject({ label: "solo", group: "solo", items: [{ label: "Hi" }] });
  });

  const seq = (layers: Layer[], layerGroups: LayerGroup[] = []) => ({ fps: 30, clips: [], layers: withGroups(layers, layerGroups), layerGroups }) as unknown as Sequence;
  const state = (s: Sequence) => s.layers!.filter((l) => l.group).map((l) => [!!l.hidden, ownState(l, "hidden")]);
  const media = () => 0;
  const hide = (s: Sequence, groups: string[], ids: string[], hidden: boolean) => applyEdit(s, { type: "layerState", ids, groups, patch: { hidden } }, media as never);

  it("are hidden as one: each layer keeps its own, and showing the group shows all of it", () => {
    let s = hide(seq(page), [], ["card-back"], true);
    expect(state(s)).toEqual([[false, false], [false, false], [true, true]]);
    s = hide(s, ["page"], [], true);
    expect(s.layerGroups).toEqual([{ path: "page", hidden: true }]);
    expect(state(s)).toEqual([[true, false], [true, false], [true, true]]);
    expect(s.layers!.find((l) => l.id === "line-we-1")!.hidden).toBeUndefined();
    // Inside a hidden group a layer is hidden with it, whatever is done to the layer.
    expect(state(hide(s, [], ["card-back"], false))).toEqual([[true, false], [true, false], [true, false]]);
    expect(state(hide(s, ["page"], [], false))).toEqual([[false, false], [false, false], [false, false]]);
  });

  it("move and end as one, with their own keys and what they turn about", () => {
    const keyed: LayerGroup[] = [{ path: "page", anchor: { x: 5, y: 5 }, keyframes: [{ property: "scale", keys: [{ at: 20, value: 100, ease: "linear" }, { at: 40, value: 200, ease: "linear" }] }] }];
    const act = (what: LayerAct, group = "page", s = seq(page, keyed)) => applyEdit(s, { type: "layers", ids: s.layers!.filter((l) => l.group?.startsWith(group)).map((l) => l.id), group, act: what }, media as never);
    const later = act({ do: "shift", by: 10 });
    expect(later.layers!.map((l) => l.start)).toEqual([20, 20, 40, 40, 25, 95]);
    expect(later.layerGroups![0]!.keyframes![0]!.keys.map((k) => k.at)).toEqual([30, 50]);
    // Never before the film.
    expect(act({ do: "shift", by: -50 }).layers![0]!.start).toBe(0);
    const aside = act({ do: "move", dx: 7, dy: -2 });
    expect([aside.layers![2]!.x, aside.layers![2]!.y, aside.layerGroups![0]!.anchor]).toEqual([7, 8, { x: 12, y: 3 }]);
    expect(act({ do: "trim", edge: "end", by: -15 }).layers!.map((l) => l.end)).toEqual([75, 60, 75, 75, 60, 99]);
    // The card is carried by the page around it: it can't go by itself, nor can the page grow by hand yet.
    expect(() => act({ do: "shift", by: 10 }, "page/card")).toThrow("It moves with its group");
    expect(() => act({ do: "grow", by: 2, about: { x: 0, y: 0 } })).toThrow("It moves with its group");
    const gone = applyEdit(seq(page, keyed), { type: "removeLayers", ids: [], group: "page" }, media as never);
    expect([gone.layers!.map((l) => l.id), gone.layerGroups]).toEqual([["line-we-1", "line-are-2", "page-note"], []]);
  });

  it("say which group holds a layer, the outermost first", () => {
    const [, , title] = seq(page, [{ path: "page/card", locked: true }, { path: "page", locked: true }]).layers!;
    expect(title).toMatchObject({ locked: true, held: { locked: { by: "page", own: false } } });
    // A name that only begins alike is another group.
    expect(withGroups([text("a", "a", 0, 1, { group: "pages" })], [{ path: "page", hidden: true }])[0]!.hidden).toBeUndefined();
  });
});

describe("a group with one thing in it", () => {
  const film = [text("only", "Hello", 0, 60, { group: "card" })];
  const [group] = groupsOf(film, 30);
  const word = group!.items![0]!;

  it("is told from that thing by which was meant", () => {
    expect(barsFor([group!], ["only"], group!.key)!.at(-1)!.group).toBe("card");
    expect(barsFor([group!], ["only"], word.key)!.at(-1)!.key).toBe(word.key);
    // Nobody said, or it is something else's: the thing itself.
    expect(barsFor([group!], ["only"])!.at(-1)!.key).toBe(word.key);
    expect(barsFor([group!], ["only"], "stored:other")!.at(-1)!.key).toBe(word.key);
  });

  it("stays what was meant after an edit", () => {
    const later = film.map((l) => ({ ...l, x: l.x + 10 }));
    expect(follow(film, later, 30, ["only"], [], group!.key).key).toBe(group!.key);
    expect(follow(film, later, 30, ["only"], [], word.key).key).toBe(word.key);
  });
});
