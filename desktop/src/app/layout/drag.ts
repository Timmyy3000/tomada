import { create } from "zustand";
import { movePanel, splitShare, type DockDest } from "./model";
import { useLayout } from "./store";
import { splitRefusal } from "./room";
import type { PanelId, Side } from "./types";

/** Pixels the pointer travels before a press on a tab becomes a drag. */
export const DRAG_THRESHOLD = 4;
/** Fraction of a stack's body at the top and bottom that splits instead of joining. */
export const EDGE_FRACTION = 0.25;

export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface DragState {
  panel: PanelId;
  x: number;
  y: number;
  /** The destination under the pointer, or null when there is none or dropping would change nothing. */
  dest: DockDest | null;
  /** Where the preview highlight goes, in viewport px. */
  preview: Rect | null;
  /** Why the destination under the pointer is refused (shown in the preview); dropping does nothing. */
  refused: string | null;
}

export const useDockDrag = create<{ drag: DragState | null }>()(() => ({ drag: null }));

const rectOf = (el: Element): Rect => {
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, width: r.width, height: r.height };
};
const inside = (r: Rect, x: number, y: number) => r.width > 0 && r.height > 0 && x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height;

/**
 * Find the drop destination under a point. Stacks carry `data-dock-stack="side:index"` and a
 * `data-dock-header` tab bar; empty or collapsed columns show `data-dock-strip="side"` while dragging.
 * The tab bar and the middle of a stack join its group; the top and bottom quarters split.
 */
export function hitTest(root: ParentNode, x: number, y: number, panel?: PanelId): { dest: DockDest; preview: Rect } | null {
  for (const el of root.querySelectorAll<HTMLElement>("[data-dock-strip]")) {
    const r = rectOf(el);
    if (inside(r, x, y)) return { dest: { kind: "column", side: el.dataset.dockStrip as Side }, preview: r };
  }
  for (const el of root.querySelectorAll<HTMLElement>("[data-dock-stack]")) {
    const r = rectOf(el);
    if (!inside(r, x, y)) continue;
    const [side, index] = el.dataset.dockStack!.split(":") as [Side, string];
    const stackIndex = Number(index);
    const header = el.querySelector("[data-dock-header]");
    const headerBottom = header ? rectOf(header).top + rectOf(header).height : r.top;
    const bodyHeight = r.top + r.height - headerBottom;
    // Joining, it gets a tab after the last one there.
    const last = [...el.querySelectorAll("[role=tab]")].at(-1);
    const tabs = last && rectOf(last);
    const join = tabs && tabs.width > 0 ? { left: tabs.left + tabs.width + 11, top: r.top + 10, width: 112, height: 34 } : r;
    if (y < headerBottom || bodyHeight <= 0) return { dest: { kind: "tab", side, stackIndex }, preview: join };
    const rel = (y - headerBottom) / bodyHeight;
    // The preview shows the space the new stack would get (Media takes more; see splitShare).
    const stack = useLayout.getState().layout[side].stacks[stackIndex];
    const part = r.height * (panel && stack ? splitShare(panel, stack) : 0.5);
    if (rel < EDGE_FRACTION) return { dest: { kind: "split", side, stackIndex, edge: "top" }, preview: { ...r, height: part } };
    if (rel > 1 - EDGE_FRACTION) return { dest: { kind: "split", side, stackIndex, edge: "bottom" }, preview: { ...r, top: r.top + r.height - part, height: part } };
    return { dest: { kind: "tab", side, stackIndex }, preview: join };
  }
  return null;
}

/**
 * Start tracking a press on a tab. Returns nothing; while the pointer moves past the threshold it
 * drives useDockDrag, drops on pointerup and cancels on Escape or pointercancel.
 * `onDragEnd(moved)` runs once a drag (not a plain click) ends.
 */
export function beginTabPress(panel: PanelId, start: { x: number; y: number; pointerId: number }, onDragEnd: (moved: boolean) => void) {
  let dragging = false;
  const set = (drag: DragState | null) => useDockDrag.setState({ drag });

  const update = (x: number, y: number) => {
    const hit = hitTest(document, x, y, panel);
    const layout = useLayout.getState().layout;
    // Dropping where the panel already is changes nothing, so it previews nothing.
    const live = hit && movePanel(layout, panel, hit.dest) !== layout ? hit : null;
    const refused = live ? splitRefusal(layout, panel, live.dest) : null;
    set({ panel, x, y, dest: refused ? null : (live?.dest ?? null), preview: live?.preview ?? null, refused });
  };
  const finish = (commit: boolean) => {
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onCancel, true);
    window.removeEventListener("keydown", onKey, true);
    document.documentElement.removeAttribute("data-dock-dragging");
    if (!dragging) return;
    const dest = useDockDrag.getState().drag?.dest ?? null;
    set(null);
    if (commit && dest) useLayout.getState().movePanel(panel, dest);
    onDragEnd(Boolean(commit && dest));
  };
  const onMove = (e: PointerEvent) => {
    if (e.pointerId !== start.pointerId) return;
    if (!dragging) {
      if (Math.hypot(e.clientX - start.x, e.clientY - start.y) < DRAG_THRESHOLD) return;
      dragging = true;
      document.documentElement.setAttribute("data-dock-dragging", "");
    }
    e.preventDefault();
    update(e.clientX, e.clientY);
  };
  const onUp = (e: PointerEvent) => {
    if (e.pointerId !== start.pointerId) return;
    if (dragging) update(e.clientX, e.clientY);
    finish(true);
  };
  const onCancel = (e: PointerEvent) => {
    if (e.pointerId === start.pointerId) finish(false);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !dragging) return;
    e.preventDefault();
    e.stopPropagation();
    finish(false);
  };
  window.addEventListener("pointermove", onMove, true);
  window.addEventListener("pointerup", onUp, true);
  window.addEventListener("pointercancel", onCancel, true);
  window.addEventListener("keydown", onKey, true);
}
