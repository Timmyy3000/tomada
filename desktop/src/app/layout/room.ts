import { splitShare, type DockDest } from "./model";
import { stackId } from "./ids";
import { LIMITS, type Layout, type PanelId, type Side } from "./types";

export const NO_ROOM = "Not enough room to split here";
/** The divider a split adds between two stacks, in CSS px. */
export const STACK_DIVIDER = 8;

/** Rendered height of a stack, or 0 when it is not on screen (nothing to measure). */
export function measuredStackHeight(side: Side, stackIndex: number): number {
  return document.getElementById(stackId(side, stackIndex))?.getBoundingClientRect().height ?? 0;
}

/**
 * Why a destination is refused, or null when it is fine: a split (or a new bottom stack) must
 * leave both stacks at least LIMITS.stack.minHeight tall. Joining a tab group always fits. A
 * stack that is not measured (collapsed, off screen) is not judged.
 */
export function splitRefusal(layout: Layout, panel: PanelId, dest: DockDest, heightOf = measuredStackHeight): string | null {
  if (dest.kind === "tab") return null;
  const stacks = layout[dest.side].stacks;
  const neighbourIndex = dest.kind === "split" ? dest.stackIndex : stacks.length - 1;
  const neighbour = stacks[neighbourIndex];
  if (!neighbour) return null;
  const height = heightOf(dest.side, neighbourIndex);
  if (!height) return null;
  const room = height - STACK_DIVIDER;
  const r = splitShare(panel, neighbour);
  return Math.min(room * r, room * (1 - r)) < LIMITS.stack.minHeight ? NO_ROOM : null;
}
