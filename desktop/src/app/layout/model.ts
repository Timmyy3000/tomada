/**
 * Pure layout operations: no React, no storage. Every exported operation returns a new
 * Layout that satisfies the invariants below, and returns the input unchanged (same
 * reference) when the operation has no effect, so callers can skip re-renders and writes.
 *
 * Invariants:
 * - every PanelId appears exactly once across both columns, but History only while it is open;
 * - no stack is empty;
 * - each stack's `active` is one of its `tabs`;
 * - shares are normalised: a column either has no shares at all, or every stack has a
 *   finite positive share and they sum to 1. A single stack never carries a share.
 */
import { DEFAULT_LAYOUT, LIMITS, STACK, type Column, type Layout, type PanelId, type Side, type Stack, firstRunWidths } from "./types";

/** The panels that always have a place. */
export const PANELS: readonly PanelId[] = ["media", "agent", "properties"];
export const ALL_PANELS: readonly PanelId[] = [...PANELS, "history"];
export const SIDES: readonly Side[] = ["left", "right"];

export type DockDest =
  /** Join the tab group at `stackIndex` and become its active tab. */
  | { kind: "tab"; side: Side; stackIndex: number }
  /** A new stack directly above or below the stack at `stackIndex`. */
  | { kind: "split"; side: Side; stackIndex: number; edge: "top" | "bottom" }
  /** A new stack at the bottom of the column. The way into an empty column. */
  | { kind: "column"; side: Side };

export interface PanelLocation {
  side: Side;
  stackIndex: number;
  tabIndex: number;
}

export function locate(layout: Layout, panel: PanelId): PanelLocation | null {
  for (const side of SIDES) {
    const stacks = layout[side].stacks;
    for (let stackIndex = 0; stackIndex < stacks.length; stackIndex++) {
      const tabIndex = stacks[stackIndex]!.tabs.indexOf(panel);
      if (tabIndex >= 0) return { side, stackIndex, tabIndex };
    }
  }
  return null;
}

/** Visible: the active tab of its stack, in a column that is not collapsed. */
export function isVisible(layout: Layout, panel: PanelId): boolean {
  const at = locate(layout, panel);
  if (!at) return false;
  const column = layout[at.side];
  return !column.collapsed && column.stacks[at.stackIndex]!.active === panel;
}

export const isHidden = (layout: Layout, panel: PanelId) => !!layout.hidden?.includes(panel);

/** The tabs a stack's strip shows: all but the hidden ones, though the active tab always shows. */
export const stripTabs = (hidden: Layout["hidden"], stack: Stack) => stack.tabs.filter((t) => t === stack.active || !hidden?.includes(t));

/** `layout` with `panel` on or off the hidden list. No `hidden` key when the list is empty. */
function withHidden(layout: Layout, panel: PanelId, hidden: boolean): Layout {
  if (isHidden(layout, panel) === hidden) return layout;
  const list = hidden ? [...(layout.hidden ?? []), panel] : layout.hidden!.filter((p) => p !== panel);
  const { hidden: _old, ...rest } = layout;
  return list.length ? { ...rest, hidden: list } : rest;
}

/** Make `panel` the active tab of its stack, back on its strip if it was hidden. Does not uncollapse; see focusPanel. */
export function setActive(layout: Layout, panel: PanelId): Layout {
  const at = locate(layout, panel);
  if (!at) return layout;
  const shown = withHidden(layout, panel, false);
  const stack = shown[at.side].stacks[at.stackIndex]!;
  if (stack.active === panel) return shown;
  return withStack(shown, at.side, at.stackIndex, { ...stack, active: panel });
}

/** Make `panel` visible: activate its tab and uncollapse its column. History, when closed, opens as a tab beside Agent. */
export function focusPanel(layout: Layout, panel: PanelId): Layout {
  const agent = panel === "history" && !locate(layout, panel) ? locate(layout, "agent") : null;
  if (agent) {
    const stack = layout[agent.side].stacks[agent.stackIndex]!;
    return focusPanel(withStack(layout, agent.side, agent.stackIndex, { ...stack, tabs: [...stack.tabs, panel] }), panel);
  }
  const next = setActive(layout, panel);
  const at = locate(next, panel);
  if (!at || !next[at.side].collapsed) return next;
  return { ...next, [at.side]: { ...next[at.side], collapsed: false } };
}

/**
 * Hide `panel` without losing it: take its tab off the strip and switch its stack to a neighbouring
 * tab; if it is the only tab its stack shows, tuck it behind the nearest other stack in the column
 * as a hidden tab; if it is alone in its column, collapse the column. No-op when it is already hidden.
 */
export function hidePanel(layout: Layout, panel: PanelId): Layout {
  if (!isVisible(layout, panel)) return layout;
  if (panel === "history") return closeHistory(layout);
  return withHidden(hideInPlace(layout, panel), panel, true);
}

/** Out of the layout: the tab before it shows, and a stack or column it had to itself goes. */
function closeHistory(layout: Layout): Layout {
  const at = locate(layout, "history")!;
  const stack = layout[at.side].stacks[at.stackIndex]!;
  const strip = stripTabs(layout.hidden, stack);
  const tabs = stack.tabs.filter((t) => t !== "history");
  const active = strip[strip.indexOf("history") - 1] ?? strip.find((t) => t !== "history") ?? tabs[0] ?? "history";
  return normalize(withStack(layout, at.side, at.stackIndex, { ...stack, tabs, active }));
}

function hideInPlace(layout: Layout, panel: PanelId): Layout {
  const at = locate(layout, panel)!;
  const column = layout[at.side];
  const stack = column.stacks[at.stackIndex]!;
  const strip = stripTabs(layout.hidden, stack);
  if (strip.length > 1) {
    const i = strip.indexOf(panel);
    const neighbour = strip[i + 1] ?? strip[i - 1]!;
    return withStack(layout, at.side, at.stackIndex, { ...stack, active: neighbour });
  }
  if (column.stacks.length > 1) {
    const targetIndex = at.stackIndex > 0 ? at.stackIndex - 1 : at.stackIndex + 1;
    const target = column.stacks[targetIndex]!;
    const moved = moveTab(layout, panel, { kind: "tab", side: at.side, stackIndex: targetIndex });
    // Keep what the user was looking at in the target stack.
    const after = locate(moved, panel)!;
    return withStack(moved, after.side, after.stackIndex, { ...moved[after.side].stacks[after.stackIndex]!, active: target.active });
  }
  return { ...layout, [at.side]: { ...column, collapsed: true } };
}

/**
 * Move `panel` to `dest`. `dest.stackIndex` refers to the layout as passed in (what the user
 * sees while dragging), before the panel leaves its current stack. The moved panel becomes the
 * active tab at its destination, and a collapsed destination column opens. Dropping a panel
 * where it already is returns the same layout.
 */
export function movePanel(layout: Layout, panel: PanelId, dest: DockDest): Layout {
  const moved = moveTab(layout, panel, dest);
  // A panel the user moves shows where it lands; hidePanel's own tuck keeps it hidden.
  return moved === layout ? layout : withHidden(moved, panel, false);
}

function moveTab(layout: Layout, panel: PanelId, dest: DockDest): Layout {
  const from = locate(layout, panel);
  if (!from) return layout;
  const destColumn = layout[dest.side];
  if (dest.kind !== "column" && (destColumn.stacks.length === 0 || !Number.isInteger(dest.stackIndex))) {
    return moveTab(layout, panel, { kind: "column", side: dest.side });
  }
  if (dest.kind !== "column" && (dest.stackIndex < 0 || dest.stackIndex >= destColumn.stacks.length)) return layout;

  const sameStack = dest.kind !== "column" && dest.side === from.side && dest.stackIndex === from.stackIndex;
  const fromStack = layout[from.side].stacks[from.stackIndex]!;
  const alone = fromStack.tabs.length === 1;
  if (sameStack && (dest.kind === "tab" || alone)) {
    // Joining its own group, or splitting off from a stack it is alone in: nothing moves.
    return dest.kind === "tab" ? focusPanel(layout, panel) : layout;
  }
  if (dest.kind === "column" && from.side === dest.side && alone && from.stackIndex === destColumn.stacks.length - 1) {
    return layout;
  }
  if (dest.kind === "split" && dest.side === from.side && alone) {
    // Splitting next to the neighbour it already touches is a no-op.
    const adjacent = dest.edge === "top" ? dest.stackIndex - 1 === from.stackIndex : dest.stackIndex + 1 === from.stackIndex;
    if (adjacent) return layout;
  }

  // 1. Take the panel out. Keep the stack's slot as a placeholder so dest indices stay valid.
  const removedTabs = fromStack.tabs.filter((t) => t !== panel);
  // The tab that takes over: one the strip shows (never a hidden one, which would surface), by the moved tab's place there.
  const strip = stripTabs(layout.hidden, fromStack);
  const shown = strip.filter((t) => t !== panel);
  const nextActive = shown.length ? shown[Math.min(strip.indexOf(panel), shown.length - 1)] : removedTabs[Math.min(from.tabIndex, removedTabs.length - 1)];
  const placeholder = Symbol("removed");
  type Slot = Stack | typeof placeholder;
  const slots: Record<Side, Slot[]> = { left: [...layout.left.stacks], right: [...layout.right.stacks] };
  slots[from.side][from.stackIndex] = removedTabs.length
    ? { ...fromStack, tabs: removedTabs, active: fromStack.active === panel ? nextActive! : fromStack.active }
    : placeholder;

  // 2. Put it at the destination.
  const target = slots[dest.side];
  if (dest.kind === "tab") {
    const stack = target[dest.stackIndex] as Stack; // not the placeholder: that case returned above
    target[dest.stackIndex] = { ...stack, tabs: [...stack.tabs, panel], active: panel };
  } else {
    // A split, or a new stack at the bottom of a column: the new stack takes part of its
    // neighbour's share (see splitShare). An empty column just gets the stack.
    let neighbourIndex = dest.kind === "split" ? dest.stackIndex : -1;
    if (dest.kind === "column") for (let i = target.length - 1; i >= 0 && neighbourIndex < 0; i--) if (target[i] !== placeholder) neighbourIndex = i;
    if (neighbourIndex < 0) {
      target.push({ tabs: [panel], active: panel });
    } else {
      const neighbour = target[neighbourIndex] as Stack;
      const n = target.filter((s) => s !== placeholder).length;
      const share = neighbour.share ?? 1 / n;
      const r = splitShare(panel, neighbour);
      const fresh: Stack = { tabs: [panel], active: panel, share: share * r };
      target[neighbourIndex] = { ...neighbour, share: share * (1 - r) };
      // Other stacks without a share get their even split made explicit so the split stays exact.
      for (let i = 0; i < target.length; i++) {
        const s = target[i]!;
        if (s !== placeholder && i !== neighbourIndex && s.share === undefined) target[i] = { ...s, share: 1 / n };
      }
      const at = dest.kind === "split" ? (dest.edge === "top" ? dest.stackIndex : dest.stackIndex + 1) : target.length;
      target.splice(at, 0, fresh);
    }
  }

  const column = (side: Side): Column => ({
    ...layout[side],
    stacks: slots[side].filter((s): s is Stack => s !== placeholder),
    collapsed: side === dest.side ? false : layout[side].collapsed,
  });
  return normalize({ ...layout, left: column("left"), right: column("right") });
}


/** The fraction of a neighbour's space a new stack takes when split off next to it. */
export function splitShare(panel: PanelId, neighbour: Stack): number {
  if (panel === "media") return STACK.mediaShare;
  if (neighbour.tabs.includes("media")) return 1 - STACK.mediaShare;
  return 0.5;
}

/**
 * Set a column's shares (one per stack, positive and finite). Returns the layout unchanged for a
 * wrong count or bad values. `undefined` for every stack returns the column to even shares.
 */
export function setShares(layout: Layout, side: Side, shares: (number | undefined)[]): Layout {
  const stacks = layout[side].stacks;
  if (shares.length !== stacks.length) return layout;
  const even = shares.every((s) => s === undefined);
  if (!even && !shares.every((s) => typeof s === "number" && Number.isFinite(s) && s > 0)) return layout;
  const next = normalizeShares(
    stacks.map((s, i) => {
      const { share: _old, ...rest } = s;
      return even ? rest : { ...rest, share: shares[i]! };
    }),
  );
  if (next.every((s, i) => s.share === stacks[i]!.share)) return layout;
  return { ...layout, [side]: { ...layout[side], stacks: next } };
}

/** Re-establish the share invariant for one column. */
export function normalizeShares(stacks: Stack[]): Stack[] {
  if (stacks.length === 0) return stacks;
  if (stacks.length === 1) {
    const { share: _drop, ...only } = stacks[0]!;
    return [only];
  }
  const valid = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x) && x > 0;
  if (stacks.every((s) => s.share === undefined)) return stacks;
  const even = 1 / stacks.length;
  const raw = stacks.map((s) => (valid(s.share) ? s.share : even));
  const sum = raw.reduce((a, b) => a + b, 0);
  return stacks.map((s, i) => ({ ...s, share: raw[i]! / sum }));
}

/** Drop empty stacks, fix `active`, normalise shares, unhide what shows. Assumes panel uniqueness already holds. */
function normalize(layout: Layout): Layout {
  const fixColumn = (column: Column): Column => {
    const stacks = column.stacks
      .filter((s) => s.tabs.length > 0)
      .map((s) => (s.tabs.includes(s.active) ? s : { ...s, active: s.tabs[0]! }));
    return { ...column, stacks: normalizeShares(stacks) };
  };
  return unhideShown({ ...layout, left: fixColumn(layout.left), right: fixColumn(layout.right) });
}

/**
 * A panel on screen isn't hidden: the active tab of a stack in an open column comes off `hidden`, whatever
 * made it active (a move that empties its neighbour, opening its column). Hidden active tabs stay hidden only
 * in a collapsed column. Returns the same layout when nothing changes.
 */
export function unhideShown(layout: Layout): Layout {
  if (!layout.hidden) return layout;
  const shown = (["left", "right"] as const).flatMap((side) => (layout[side].collapsed ? [] : layout[side].stacks.map((s) => s.active)));
  const hidden = layout.hidden.filter((p) => !shown.includes(p));
  if (hidden.length === layout.hidden.length) return layout;
  const { hidden: _old, ...rest } = layout;
  return hidden.length ? { ...rest, hidden } : rest;
}

function withStack(layout: Layout, side: Side, index: number, stack: Stack): Layout {
  const stacks = layout[side].stacks.map((s, i) => (i === index ? stack : s));
  return { ...layout, [side]: { ...layout[side], stacks } };
}

/* ---------- Saved-layout validation ---------- */

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);
const isPanel = (x: unknown): x is PanelId => typeof x === "string" && (ALL_PANELS as readonly string[]).includes(x);

function readSize(x: unknown, limits: { min: number; max: number }, fallback: number): number {
  if (typeof x !== "number" || !Number.isFinite(x)) return fallback;
  return Math.round(Math.min(limits.max, Math.max(limits.min, x)));
}

/**
 * Turn any saved value into a valid Layout. Never throws. Keeps every piece it can and falls back
 * to `fallback` (the first-run layout for this window, 21F) for the rest: unknown and duplicate panels are dropped, missing panels are
 * added to the right column, sizes are clamped to LIMITS, and anything unrecognisable (bad
 * version, non-JSON text, null, an array) yields the default.
 */
export function validateLayout(input: unknown, fallback: Layout = DEFAULT_LAYOUT): Layout {
  let value = input;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return fallback;
    }
  }
  if (!isRecord(value) || value.version !== 1) return fallback;

  const seen = new Set<PanelId>();
  const readColumn = (x: unknown, side: Side): Column => {
    const column = fallback[side];
    if (!isRecord(x)) return { ...column, stacks: [] };
    const stacks: Stack[] = [];
    for (const s of Array.isArray(x.stacks) ? x.stacks : []) {
      if (!isRecord(s) || !Array.isArray(s.tabs)) continue;
      const tabs: PanelId[] = [];
      for (const t of s.tabs) {
        if (isPanel(t) && !seen.has(t)) {
          seen.add(t);
          tabs.push(t);
        }
      }
      if (tabs.length === 0) continue;
      const active = isPanel(s.active) && tabs.includes(s.active) ? s.active : tabs[0]!;
      const share = typeof s.share === "number" && Number.isFinite(s.share) && s.share > 0 ? s.share : undefined;
      stacks.push(share === undefined ? { tabs, active } : { tabs, active, share });
    }
    return {
      stacks,
      width: readSize(x.width, LIMITS[side], column.width),
      collapsed: typeof x.collapsed === "boolean" ? x.collapsed : column.collapsed,
    };
  };

  const left = readColumn(value.left, "left");
  const right = readColumn(value.right, "right");
  const missing = PANELS.filter((p) => !seen.has(p));
  if (missing.length) {
    if (right.stacks.length) {
      const last = right.stacks[right.stacks.length - 1]!;
      right.stacks[right.stacks.length - 1] = { ...last, tabs: [...last.tabs, ...missing] };
    } else {
      right.stacks.push({ tabs: [...missing], active: missing[0]! });
    }
  }
  const t = value.timelineHeight;
  const timelineHeight = t === null || t === undefined || typeof t !== "number" || !Number.isFinite(t) ? null : readSize(t, LIMITS.timeline, 0);
  // Without the flag: set by hand when its widths, as they were saved, aren't any window's first-run widths.
  const width = (side: unknown, column: Column) => (isRecord(side) && typeof side.width === "number" ? side.width : column.width);
  const userSized = "userSized" in value ? value.userSized === true : !firstRunWidths(width(value.left, left), width(value.right, right));
  const saved: unknown[] = Array.isArray(value.hidden) ? value.hidden : [];
  const hidden = PANELS.filter((p) => saved.includes(p));
  return normalize({ version: 1, left, right, timelineHeight, ...(userSized ? { userSized: true as const } : {}), ...(hidden.length ? { hidden } : {}) });
}

/** True when the layout satisfies every invariant. For tests and debug assertions. */
export function checkInvariants(layout: Layout): string[] {
  const problems: string[] = [];
  const all = [...layout.left.stacks, ...layout.right.stacks].flatMap((s) => s.tabs);
  for (const p of PANELS) {
    const n = all.filter((t) => t === p).length;
    if (n !== 1) problems.push(`${p} appears ${n} times`);
  }
  if (all.filter((t) => t !== "history").length !== PANELS.length || all.filter((t) => t === "history").length > 1) problems.push(`unexpected panels: ${all.join(",")}`);
  for (const side of SIDES) {
    const stacks = layout[side].stacks;
    stacks.forEach((s, i) => {
      if (s.tabs.length === 0) problems.push(`${side}[${i}] is empty`);
      if (!s.tabs.includes(s.active)) problems.push(`${side}[${i}] active ${s.active} not in tabs`);
    });
    const shares = stacks.map((s) => s.share);
    if (stacks.length === 1 && shares[0] !== undefined) problems.push(`${side} single stack has a share`);
    if (stacks.length > 1 && !shares.every((x) => x === undefined)) {
      if (!shares.every((x) => typeof x === "number" && Number.isFinite(x) && x > 0)) problems.push(`${side} has a missing or bad share`);
      else if (Math.abs(shares.reduce((a, b) => a! + b!, 0)! - 1) > 1e-9) problems.push(`${side} shares do not sum to 1`);
    }
  }
  return problems;
}

/** Stack indices a column shows: all, or none while it is collapsed. */
export const shownStacks = (column: Column): number[] => (column.collapsed ? [] : column.stacks.map((_, i) => i));

/** A stack's minimum height: the largest minimum of its tabs. */
export const stackMinHeight = (stack: Stack) => Math.max(...stack.tabs.map((t) => STACK.minHeight[t]));

/**
 * Rendered heights for stacks with these shares and minimums in a column of this height (dividers
 * included). Shares are kept; only the rendering clamps: a stack below its minimum is raised to it
 * and the others give up their slack above their own minimums, in proportion. When even the
 * minimums do not fit, every stack gets its minimum and the column scrolls.
 */
export function fitStackHeights(shares: number[], mins: number[], columnHeight: number): number[] {
  const n = shares.length;
  if (n === 0) return [];
  const room = Math.max(0, columnHeight - STACK.divider * (n - 1));
  const minTotal = mins.reduce((a, b) => a + b, 0);
  if (minTotal >= room) return [...mins];
  const total = shares.reduce((a, b) => a + b, 0) || 1;
  let heights = shares.map((s) => (room * s) / total);
  // Raise short stacks to their minimum, taking the difference from the others' slack; repeat
  // until stable (a stack that gives may itself reach its minimum).
  for (let pass = 0; pass < n; pass++) {
    const fixed = heights.map((h, i) => h <= mins[i]!);
    const need = heights.reduce((a, h, i) => a + (fixed[i] ? mins[i]! - h : 0), 0);
    if (need <= 1e-9) break;
    const slack = heights.reduce((a, h, i) => a + (fixed[i] ? 0 : h - mins[i]!), 0);
    heights = heights.map((h, i) => (fixed[i] ? mins[i]! : h - (need * (h - mins[i]!)) / slack));
  }
  return heights;
}

/**
 * Move the divider below stack `n` so the stacks above it (with their dividers) take `top` px.
 * Space comes from the nearest stacks on the other side first, each down to its minimum.
 */
export function moveStackDivider(heights: number[], mins: number[], n: number, top: number): number[] {
  const next = [...heights];
  const current = heights.slice(0, n + 1).reduce((a, b) => a + b, 0) + STACK.divider * n;
  let delta = top - current;
  if (delta > 0) {
    for (let k = n + 1; k < next.length && delta > 0; k++) {
      const take = Math.min(delta, Math.max(0, next[k]! - mins[k]!));
      next[k]! -= take;
      next[n]! += take;
      delta -= take;
    }
  } else if (delta < 0) {
    let want = -delta;
    for (let k = n; k >= 0 && want > 0; k--) {
      const take = Math.min(want, Math.max(0, next[k]! - mins[k]!));
      next[k]! -= take;
      next[n + 1]! += take;
      want -= take;
    }
  }
  return next;
}
