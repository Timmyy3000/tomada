import { describe, expect, it } from "vitest";
import { checkInvariants, setShares, focusPanel, hidePanel, isVisible, stripTabs, unhideShown, locate, movePanel, normalizeShares, setActive, validateLayout, type DockDest } from "../model";
import { DEFAULT_LAYOUT, defaultLayout, LIMITS, type Layout, type PanelId } from "../types";

const ok = (l: Layout) => expect(checkInvariants(l)).toEqual([]);
const shape = (l: Layout) => ({
  left: l.left.stacks.map((s) => `${s.tabs.join("+")}:${s.active}`),
  right: l.right.stacks.map((s) => `${s.tabs.join("+")}:${s.active}`),
});

/** Properties on the left under Media, Agent alone on the right. */
const propsLeft = movePanel(DEFAULT_LAYOUT, "properties", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" });

describe("default layout", () => {
  it("satisfies the invariants", () => ok(DEFAULT_LAYOUT));
  it("shows media and agent, keeps properties behind agent", () => {
    expect(isVisible(DEFAULT_LAYOUT, "media")).toBe(true);
    expect(isVisible(DEFAULT_LAYOUT, "agent")).toBe(true);
    expect(isVisible(DEFAULT_LAYOUT, "properties")).toBe(false);
  });
});

describe("History", () => {
  it("is in the layout only while it is open: a tab beside Agent, wherever that is", () => {
    const open = focusPanel(DEFAULT_LAYOUT, "history");
    ok(open);
    expect(shape(open).right).toEqual(["agent+properties+history:history"]);
    expect(validateLayout(JSON.stringify(open))).toEqual(open);
    expect(shape(hidePanel(open, "history")).right).toEqual(["agent+properties:properties"]);
    expect(locate(hidePanel(open, "history"), "history")).toBeNull();
    const agentLeft = movePanel(DEFAULT_LAYOUT, "agent", { kind: "column", side: "left" });
    expect(shape(focusPanel(agentLeft, "history")).left).toEqual(["media:media", "agent+history:history"]);
    const shut = { ...DEFAULT_LAYOUT, right: { ...DEFAULT_LAYOUT.right, collapsed: true } };
    expect(isVisible(focusPanel(shut, "history"), "history")).toBe(true);
  });

  it("leaves nothing empty behind when it had a stack or a column to itself", () => {
    const open = focusPanel(DEFAULT_LAYOUT, "history");
    const below = movePanel(open, "history", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
    ok(below);
    expect(hidePanel(below, "history")).toEqual({ ...DEFAULT_LAYOUT, right: { ...DEFAULT_LAYOUT.right, stacks: [{ tabs: ["agent", "properties"], active: "properties" }] } });
    const alone = movePanel(movePanel(open, "agent", { kind: "column", side: "left" }), "properties", { kind: "column", side: "left" });
    expect(shape(alone).right).toEqual(["history:history"]);
    ok(hidePanel(alone, "history"));
    expect(shape(hidePanel(alone, "history")).right).toEqual([]);
  });
});

describe("movePanel", () => {
  it("moves Properties to the left as a split, leaving Agent open on the right", () => {
    ok(propsLeft);
    expect(shape(propsLeft)).toEqual({ left: ["media:media", "properties:properties"], right: ["agent:agent"] });
    // Media keeps the larger share when split with another panel.
    expect(propsLeft.left.stacks.map((s) => s.share)).toEqual([0.6, 0.4]);
    expect(isVisible(propsLeft, "properties")).toBe(true);
    expect(isVisible(propsLeft, "agent")).toBe(true);
  });

  it("splits Agent and Properties in the right column so both are visible", () => {
    const l = movePanel(DEFAULT_LAYOUT, "properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
    ok(l);
    expect(shape(l).right).toEqual(["agent:agent", "properties:properties"]);
    expect(isVisible(l, "agent") && isVisible(l, "properties")).toBe(true);
  });

  it("splits above with edge top", () => {
    const l = movePanel(DEFAULT_LAYOUT, "properties", { kind: "split", side: "right", stackIndex: 0, edge: "top" });
    expect(shape(l).right).toEqual(["properties:properties", "agent:agent"]);
  });

  it("joins a tab group and becomes its active tab", () => {
    const l = movePanel(DEFAULT_LAYOUT, "media", { kind: "tab", side: "right", stackIndex: 0 });
    ok(l);
    expect(shape(l)).toEqual({ left: [], right: ["agent+properties+media:media"] });
  });

  it("moves into an empty column, with kind column or a tab drop on it", () => {
    const emptied = movePanel(DEFAULT_LAYOUT, "media", { kind: "tab", side: "right", stackIndex: 0 });
    const a = movePanel(emptied, "agent", { kind: "column", side: "left" });
    const b = movePanel(emptied, "agent", { kind: "tab", side: "left", stackIndex: 0 });
    for (const l of [a, b]) {
      ok(l);
      expect(shape(l)).toEqual({ left: ["agent:agent"], right: ["properties+media:media"] });
    }
  });

  it("adjusts indices when the source stack disappears above the destination", () => {
    // left: media / properties ; move media below properties.
    const l = movePanel(propsLeft, "media", { kind: "split", side: "left", stackIndex: 1, edge: "bottom" });
    ok(l);
    expect(shape(l).left).toEqual(["properties:properties", "media:media"]);
    // and into the right group when its own stack vanishes
    const m = movePanel(propsLeft, "media", { kind: "tab", side: "left", stackIndex: 1 });
    expect(shape(m).left).toEqual(["properties+media:media"]);
    expect(m.left.stacks[0]!.share).toBeUndefined();
  });

  it("picks a neighbouring tab as active when the active tab leaves", () => {
    const l = movePanel(DEFAULT_LAYOUT, "agent", { kind: "column", side: "left" });
    expect(shape(l)).toEqual({ left: ["media:media", "agent:agent"], right: ["properties:properties"] });
  });

  it("opens a collapsed destination column", () => {
    const collapsed = { ...DEFAULT_LAYOUT, left: { ...DEFAULT_LAYOUT.left, collapsed: true } };
    const l = movePanel(collapsed, "properties", { kind: "tab", side: "left", stackIndex: 0 });
    expect(l.left.collapsed).toBe(false);
    expect(isVisible(l, "properties")).toBe(true);
  });

  it("is a no-op when dropped where it already is", () => {
    const cases: [Layout, PanelId, DockDest][] = [
      [DEFAULT_LAYOUT, "agent", { kind: "tab", side: "right", stackIndex: 0 }],
      [DEFAULT_LAYOUT, "media", { kind: "split", side: "left", stackIndex: 0, edge: "top" }],
      [DEFAULT_LAYOUT, "media", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" }],
      [DEFAULT_LAYOUT, "media", { kind: "column", side: "left" }],
      [propsLeft, "properties", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" }],
      [propsLeft, "media", { kind: "split", side: "left", stackIndex: 1, edge: "top" }],
      [DEFAULT_LAYOUT, "agent", { kind: "tab", side: "right", stackIndex: 5 }],
      [DEFAULT_LAYOUT, "agent", { kind: "split", side: "left", stackIndex: -1, edge: "top" }],
    ];
    for (const [l, p, d] of cases) expect(movePanel(l, p, d)).toBe(l);
  });

  it("joining its own group activates it", () => {
    const l = movePanel(DEFAULT_LAYOUT, "properties", { kind: "tab", side: "right", stackIndex: 0 });
    expect(shape(l).right).toEqual(["agent+properties:properties"]);
  });

  it("halves a non-Media target's share and keeps others", () => {
    const three = movePanel(propsLeft, "agent", { kind: "split", side: "left", stackIndex: 1, edge: "bottom" });
    ok(three);
    three.left.stacks.forEach((s, i) => expect(s.share).toBeCloseTo([0.6, 0.2, 0.2][i]!));
    expect(three.right.stacks).toEqual([]);
  });

  it("keeps the invariants over a long random sequence", () => {
    let seed = 7;
    const rand = (n: number) => {
      seed = (seed * 1103515245 + 12345) % 2 ** 31;
      return seed % n;
    };
    let l = DEFAULT_LAYOUT;
    const panels: PanelId[] = ["media", "agent", "properties"];
    for (let i = 0; i < 2000; i++) {
      const panel = panels[rand(3)]!;
      const side = rand(2) ? "left" : "right";
      const n = l[side].stacks.length + 1;
      const kind = rand(5);
      if (kind === 0) l = movePanel(l, panel, { kind: "tab", side, stackIndex: rand(n) });
      else if (kind === 1) l = movePanel(l, panel, { kind: "split", side, stackIndex: rand(n), edge: rand(2) ? "top" : "bottom" });
      else if (kind === 2) l = movePanel(l, panel, { kind: "column", side });
      else if (kind === 3) l = hidePanel(l, panel);
      else l = focusPanel(l, panel);
      expect(checkInvariants(l)).toEqual([]);
    }
  });
});

describe("shares", () => {
  it("gives Media 0.6 when it is split off, or split against, and for a new bottom stack", () => {
    const split = movePanel(DEFAULT_LAYOUT, "media", { kind: "split", side: "right", stackIndex: 0, edge: "top" });
    expect(shape(split).right).toEqual(["media:media", "agent+properties:agent"]);
    expect(split.right.stacks.map((s) => s.share)).toEqual([0.6, 0.4]);
    const column = movePanel(DEFAULT_LAYOUT, "agent", { kind: "column", side: "left" });
    expect(shape(column).left).toEqual(["media:media", "agent:agent"]);
    expect(column.left.stacks.map((s) => s.share)).toEqual([0.6, 0.4]);
    const plain = movePanel(DEFAULT_LAYOUT, "properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
    expect(plain.right.stacks.map((s) => s.share)).toEqual([0.5, 0.5]);
  });

  it("setShares writes normalised shares, returns to even, and refuses bad input", () => {
    const l = setShares(propsLeft, "left", [3, 1]);
    ok(l);
    expect(l.left.stacks.map((s) => s.share)).toEqual([0.75, 0.25]);
    const even = setShares(l, "left", [undefined, undefined]);
    expect(even.left.stacks.map((s) => s.share)).toEqual([undefined, undefined]);
    expect(setShares(l, "left", [1])).toBe(l);
    expect(setShares(l, "left", [1, -1])).toBe(l);
    expect(setShares(l, "left", [1, NaN])).toBe(l);
    expect(setShares(l, "left", [0.75, 0.25])).toBe(l);
  });
});

describe("setActive, focusPanel, hidePanel", () => {
  it("setActive switches tab without uncollapsing", () => {
    const collapsed = { ...DEFAULT_LAYOUT, right: { ...DEFAULT_LAYOUT.right, collapsed: true } };
    const l = setActive(collapsed, "properties");
    expect(l.right.stacks[0]!.active).toBe("properties");
    expect(l.right.collapsed).toBe(true);
    expect(isVisible(l, "properties")).toBe(false);
    expect(setActive(l, "properties")).toBe(l);
  });

  it("focusPanel activates and uncollapses", () => {
    const collapsed = { ...DEFAULT_LAYOUT, right: { ...DEFAULT_LAYOUT.right, collapsed: true } };
    const l = focusPanel(collapsed, "properties");
    expect(isVisible(l, "properties")).toBe(true);
    expect(focusPanel(l, "properties")).toBe(l);
  });

  it("hidePanel switches to a neighbour tab", () => {
    const l = hidePanel(DEFAULT_LAYOUT, "agent");
    expect(shape(l).right).toEqual(["agent+properties:properties"]);
    expect(isVisible(l, "agent")).toBe(false);
  });

  it("hidePanel tucks a lone stack behind its neighbour, keeping the neighbour's tab", () => {
    const l = hidePanel(propsLeft, "properties");
    ok(l);
    expect(shape(l).left).toEqual(["media+properties:media"]);
    expect(isVisible(l, "media")).toBe(true);
  });

  it("hidePanel collapses a column it is alone in", () => {
    const l = hidePanel(DEFAULT_LAYOUT, "media");
    expect(l.left.collapsed).toBe(true);
    expect(locate(l, "media")).toEqual({ side: "left", stackIndex: 0, tabIndex: 0 });
  });

  it("hidePanel takes the tab off its strip, and showing or moving it puts it back", () => {
    const l = hidePanel(DEFAULT_LAYOUT, "agent");
    expect(l.hidden).toEqual(["agent"]);
    expect(stripTabs(l.hidden, l.right.stacks[0]!)).toEqual(["properties"]);
    const shown = focusPanel(l, "agent");
    expect(shown.hidden).toBeUndefined();
    expect(shown).toEqual(DEFAULT_LAYOUT);
    expect(setActive(l, "agent").hidden).toBeUndefined();
    expect(movePanel(l, "agent", { kind: "column", side: "left" }).hidden).toBeUndefined();
  });

  it("hidePanel of the last tab a stack shows tucks or collapses, and the active tab keeps its tab", () => {
    const l = hidePanel(hidePanel(DEFAULT_LAYOUT, "agent"), "properties");
    ok(l);
    expect(l.right.collapsed).toBe(true);
    expect(l.hidden).toEqual(["agent", "properties"]);
    expect(stripTabs(l.hidden, l.right.stacks[0]!)).toEqual(["properties"]);
  });

  it("unhides a hidden tab a move leaves active, so moving back doesn't lose it (L17 review)", () => {
    const hidden = hidePanel(DEFAULT_LAYOUT, "agent");
    // Properties leaves; Agent is the only tab left, so it shows and is no longer hidden.
    const moved = movePanel(hidden, "properties", { kind: "column", side: "left" });
    expect(moved.right.stacks[0]).toMatchObject({ tabs: ["agent"], active: "agent" });
    expect(moved.hidden).toBeUndefined();
    // Properties comes back into that stack: Agent keeps its tab, and a save keeps it too.
    const back = movePanel(moved, "properties", { kind: "tab", side: "right", stackIndex: 0 });
    ok(back);
    expect(stripTabs(back.hidden, back.right.stacks[0]!)).toEqual(expect.arrayContaining(["agent", "properties"]));
    expect(validateLayout(JSON.stringify(back), DEFAULT_LAYOUT).hidden).toBeUndefined();
  });

  it("hands a moved-out active tab's place to a shown tab, never a hidden one (L17 review)", () => {
    const three = { ...DEFAULT_LAYOUT, left: { ...DEFAULT_LAYOUT.left, stacks: [] }, right: { ...DEFAULT_LAYOUT.right, stacks: [{ tabs: ["properties", "agent", "media"] as PanelId[], active: "media" as PanelId }] } };
    // As View > Hide Agent leaves it (hidePanel on this exact stack).
    const hidden: Layout = { ...three, hidden: ["agent"] };
    expect(stripTabs(hidden.hidden, hidden.right.stacks[0]!)).toEqual(["properties", "media"]);
    const moved = movePanel(hidden, "media", { kind: "column", side: "left" });
    ok(moved);
    expect(moved.right.stacks[0]).toMatchObject({ tabs: ["properties", "agent"], active: "properties" });
    expect(moved.hidden).toEqual(["agent"]);
  });

  it("unhideShown keeps a hidden active tab hidden only while its column is collapsed", () => {
    const l = hidePanel(hidePanel(DEFAULT_LAYOUT, "agent"), "properties");
    expect(unhideShown(l)).toBe(l);
    const opened = unhideShown({ ...l, right: { ...l.right, collapsed: false } });
    expect(opened.hidden).toEqual(["agent"]);
    expect(unhideShown(DEFAULT_LAYOUT)).toBe(DEFAULT_LAYOUT);
  });

  it("keeps hidden panels across a save, dropping unknown names", () => {
    const l = hidePanel(DEFAULT_LAYOUT, "agent");
    expect(validateLayout(JSON.stringify(l), DEFAULT_LAYOUT).hidden).toEqual(["agent"]);
    expect(validateLayout(JSON.stringify({ ...l, hidden: ["agent", "nope", 3] }), DEFAULT_LAYOUT).hidden).toEqual(["agent"]);
    expect(validateLayout(JSON.stringify({ ...l, hidden: [] }), DEFAULT_LAYOUT)).not.toHaveProperty("hidden");
  });

  it("hidePanel of a hidden panel is a no-op", () => {
    expect(hidePanel(DEFAULT_LAYOUT, "properties")).toBe(DEFAULT_LAYOUT);
  });
});

describe("normalizeShares", () => {
  it("leaves all-absent shares absent and strips a single stack's share", () => {
    const s = [{ tabs: ["agent" as const], active: "agent" as const }];
    expect(normalizeShares([{ ...s[0]!, share: 0.3 }])).toEqual(s);
    expect(normalizeShares([...s, { tabs: ["media"], active: "media" }])).toEqual([...s, { tabs: ["media"], active: "media" }]);
  });
  it("fills missing or bad shares evenly and rescales to 1", () => {
    const out = normalizeShares([
      { tabs: ["agent"], active: "agent", share: 2 },
      { tabs: ["media"], active: "media", share: NaN },
      { tabs: ["properties"], active: "properties" },
    ]);
    const shares = out.map((s) => s.share!);
    expect(shares.reduce((a, b) => a + b)).toBeCloseTo(1);
    expect(shares[1]).toBeCloseTo(shares[2]!);
    expect(shares[0]! / shares[1]!).toBeCloseTo(6);
  });
});

describe("validateLayout", () => {
  it("round-trips a valid layout", () => {
    const sized = { ...propsLeft, userSized: true as const };
    expect(validateLayout(JSON.parse(JSON.stringify(sized)))).toEqual(sized);
    expect(validateLayout(JSON.stringify(sized))).toEqual(sized);
  });

  it("reads a layout saved before userSized as set by hand only when its widths are no window's first-run widths", () => {
    const { userSized: _a, ...firstRun } = validateLayout(defaultLayout(1440));
    expect(validateLayout(firstRun).userSized).toBeUndefined(); // 351/336, as L15 saved it: follows the window
    expect(validateLayout({ ...firstRun, left: { ...firstRun.left, width: 420 } }).userSized).toBe(true);
    expect(validateLayout({ ...firstRun, userSized: false }).userSized).toBeUndefined();
  });

  it.each([
    ["null", null],
    ["undefined", undefined],
    ["an array", [DEFAULT_LAYOUT]],
    ["a number", 42],
    ["non-JSON text", "{not json"],
    ["JSON null text", "null"],
    ["a bad version", { ...DEFAULT_LAYOUT, version: 2 }],
    ["no version", { left: DEFAULT_LAYOUT.left, right: DEFAULT_LAYOUT.right }],
  ])("returns the default for %s", (_name, value) => {
    expect(validateLayout(value)).toEqual(DEFAULT_LAYOUT);
  });

  it("drops duplicate panels, keeping the first", () => {
    const l = validateLayout({
      version: 1,
      left: { stacks: [{ tabs: ["agent", "media"], active: "media" }], width: 300, collapsed: false },
      right: { stacks: [{ tabs: ["agent"], active: "agent" }, { tabs: ["properties", "media"], active: "media" }], width: 300, collapsed: false },
      timelineHeight: null,
    });
    ok(l);
    expect(shape(l)).toEqual({ left: ["agent+media:media"], right: ["properties:properties"] });
  });

  it("adds missing panels to the right column", () => {
    const l = validateLayout({ version: 1, left: { stacks: [{ tabs: ["agent"], active: "agent" }], width: 260, collapsed: false }, right: { stacks: [], width: 320, collapsed: false }, timelineHeight: null });
    ok(l);
    expect(shape(l)).toEqual({ left: ["agent:agent"], right: ["media+properties:media"] });
    const m = validateLayout({ version: 1, left: { stacks: [] }, right: { stacks: [{ tabs: ["agent"], active: "agent" }] } });
    expect(shape(m).right).toEqual(["agent+media+properties:agent"]);
  });

  it("drops unknown panel ids and fixes a bad active", () => {
    const l = validateLayout({
      version: 1,
      left: { stacks: [{ tabs: ["media", "effects", 3], active: "effects" }, { tabs: ["nope"], active: "nope" }], width: 240, collapsed: false },
      right: DEFAULT_LAYOUT.right,
      timelineHeight: null,
    });
    ok(l);
    expect(shape(l).left).toEqual(["media:media"]);
  });

  it("clamps sizes and replaces NaN or wrong types with defaults", () => {
    const l = validateLayout({
      ...DEFAULT_LAYOUT,
      left: { ...DEFAULT_LAYOUT.left, width: 9999, collapsed: "yes" },
      right: { ...DEFAULT_LAYOUT.right, width: Number.NaN },
      timelineHeight: -5,
    });
    expect(l.left.width).toBe(LIMITS.left.max);
    expect(l.left.collapsed).toBe(false);
    expect(l.right.width).toBe(DEFAULT_LAYOUT.right.width);
    expect(l.timelineHeight).toBe(LIMITS.timeline.min);
    expect(validateLayout({ ...DEFAULT_LAYOUT, timelineHeight: "tall" }).timelineHeight).toBeNull();
    expect(validateLayout({ ...DEFAULT_LAYOUT, timelineHeight: 300.4 }).timelineHeight).toBe(300);
  });

  it("normalises saved shares", () => {
    const l = validateLayout({ ...propsLeft, left: { ...propsLeft.left, stacks: propsLeft.left.stacks.map((s) => ({ ...s, share: 3 })) } });
    expect(l.left.stacks.map((s) => s.share)).toEqual([0.5, 0.5]);
  });

  it("recovers columns that are not objects", () => {
    const l = validateLayout({ version: 1, left: "x", right: null, timelineHeight: null });
    ok(l);
    expect(l.left.width).toBe(DEFAULT_LAYOUT.left.width);
    expect(shape(l)).toEqual({ left: [], right: ["media+agent+properties:media"] });
  });
});
