import { movePanel, stackMinHeight, type DockDest } from "./model";
import { STACK, type Layout, type PanelId, type Side } from "./types";

export const NO_ROOM = "Not enough room to split here";

/** Rendered height of a side column, or 0 when it is not on screen (nothing to measure). */
export function measuredColumnHeight(side: Side): number {
  return document.querySelector(`[data-dock-column="${side}"]`)?.getBoundingClientRect().height ?? 0;
}

/**
 * Why a split (or a new bottom stack) is refused, or null when it fits. Heights clamp toward
 * each stack's minimum first; a split is refused only when the destination column cannot hold
 * the minimums of all its stacks plus the dividers. Joining a tab group is never refused. A
 * column that is not measured (collapsed, off screen) is not judged.
 */
export function splitRefusal(layout: Layout, panel: PanelId, dest: DockDest, columnHeight = measuredColumnHeight): string | null {
  if (dest.kind === "tab") return null;
  const height = columnHeight(dest.side);
  if (!height) return null;
  const stacks = movePanel(layout, panel, dest)[dest.side].stacks;
  const needed = stacks.reduce((a, s) => a + stackMinHeight(s), 0) + STACK.divider * (stacks.length - 1);
  return needed > height ? NO_ROOM : null;
}
