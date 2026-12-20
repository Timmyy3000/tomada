import { useEffect, useRef } from "react";
import { create } from "zustand";
import type { Id, ReferenceTarget } from "../../domain/types";

/**
 * Drag and drop inside the app, driven by pointer events rather than HTML5 drag
 * and drop.
 *
 * Why: the desktop window keeps Tauri's drag-drop handler on (`dragDropEnabled`),
 * because that is the only way to get the real paths of files dropped from the
 * OS. On Windows that handler replaces WebView2's OLE drop target, so HTML5
 * drags inside the page never reach a drop target (see wry's
 * `drag_drop_handler` docs and "Drag and drop" in desktop/README.md). Pointer events don't go
 * through OLE, so they work with the handler on, on every platform.
 *
 * OS file drags arrive from the host as positions and paths and are routed
 * through the same zones (`routeFileDrag`), so the Media panel and the
 * timeline handle both kinds in one place.
 */
export type DragItem =
  /** A Media item. `meta` and `thumbnailUrl` only dress the ghost card. */
  | { kind: "asset"; assetId: Id; label: string; meta?: string; thumbnailUrl?: string }
  | { kind: "reference"; target: ReferenceTarget }
  | { kind: "files"; paths: string[] };

/** What a zone says about the item under the pointer. A refusal carries the plain reason shown with the pointer. */
export type Verdict = { ok: true } | { ok: false; reason: string };

export interface DropZone {
  /** Hover at a viewport point. Null means this zone ignores the item (it isn't a target for it). */
  over(item: DragItem, x: number, y: number): Verdict | null;
  /** The pointer left, the drag was cancelled, or the item was dropped elsewhere: clear hover feedback. */
  leave(): void;
  /**
   * The item was released here. The zone re-plans against the current state and
   * either commits or says why not; it is called even after a refusing hover so
   * the reason is always shown.
   */
  drop(item: DragItem, x: number, y: number): void;
}

export interface ItemDragState {
  item: DragItem | null;
  /** "pointer" for drags inside the app (the app draws the ghost); "os" for files from the OS (the OS draws it). */
  source: "pointer" | "os" | null;
  x: number;
  y: number;
  /** The zone under the pointer that takes the item, if any. */
  zone: string | null;
  verdict: Verdict | null;
}

const IDLE: ItemDragState = { item: null, source: null, x: 0, y: 0, zone: null, verdict: null };
export const useItemDrag = create<ItemDragState>()(() => IDLE);

const zones = new Map<string, DropZone>();

/** Pixels the pointer travels before a press becomes a drag. */
export const ITEM_DRAG_THRESHOLD = 4;

/** Zone elements carry `data-drop-zone="name"`. The drag ghost has no pointer events, so it is never hit. */
export function zoneAt(x: number, y: number): string | null {
  const el = document.elementFromPoint?.(x, y);
  return el?.closest<HTMLElement>("[data-drop-zone]")?.dataset.dropZone ?? null;
}

export function registerDropZone(name: string, zone: DropZone): () => void {
  zones.set(name, zone);
  return () => {
    if (zones.get(name) !== zone) return;
    zones.delete(name);
    if (useItemDrag.getState().zone === name) useItemDrag.setState({ zone: null, verdict: null });
  };
}

/** Register a zone for the component's lifetime; the latest handlers are always used. */
export function useDropZone(name: string, zone: DropZone) {
  const ref = useRef(zone);
  ref.current = zone;
  useEffect(
    () =>
      registerDropZone(name, {
        over: (item, x, y) => ref.current.over(item, x, y),
        leave: () => ref.current.leave(),
        drop: (item, x, y) => ref.current.drop(item, x, y),
      }),
    [name],
  );
}

/** Move a drag to a point: tell the zone it left, if it changed, and ask the one under the point. */
export function dragTo(item: DragItem, source: "pointer" | "os", x: number, y: number) {
  const prev = useItemDrag.getState().zone;
  const name = zoneAt(x, y);
  const zone = name ? zones.get(name) : undefined;
  if (prev && prev !== name) zones.get(prev)?.leave();
  const verdict = zone ? zone.over(item, x, y) : null;
  if (!verdict && zone && prev === name) zone.leave();
  useItemDrag.setState({ item, source, x, y, zone: verdict ? name : null, verdict });
}

/** Release at a point. Returns whether a zone took the drop (it then commits or explains). */
export function dropAt(item: DragItem, source: "pointer" | "os", x: number, y: number): boolean {
  dragTo(item, source, x, y);
  const { zone: name } = useItemDrag.getState();
  const zone = name ? zones.get(name) : undefined;
  useItemDrag.setState(IDLE);
  if (!zone) return false;
  zone.drop(item, x, y);
  return true;
}

export function cancelDrag() {
  const { zone } = useItemDrag.getState();
  if (zone) zones.get(zone)?.leave();
  useItemDrag.setState(IDLE);
}

/**
 * Start tracking a press that may become a drag of `item`. Past the threshold
 * the item follows the pointer; release drops it on the zone underneath,
 * Escape, pointercancel or losing the window cancel. A release outside the
 * window that never reaches us is caught on the next move (no buttons held).
 */
export function beginItemDrag(
  item: DragItem,
  start: { clientX: number; clientY: number; pointerId: number; target?: EventTarget | null },
  opts: { onDragStart?: () => void; onDragEnd?: (dropped: boolean) => void } = {},
) {
  let dragging = false;
  const el = start.target instanceof Element ? start.target : null;
  const stop = () => {
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onCancel, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", onCancel);
    document.documentElement.removeAttribute("data-item-dragging");
    try {
      if (el?.hasPointerCapture?.(start.pointerId)) el.releasePointerCapture(start.pointerId);
    } catch {
      /* already released */
    }
  };
  const finish = (x: number, y: number) => {
    stop();
    if (!dragging) return;
    swallowNextClick();
    const dropped = dropAt(item, "pointer", x, y);
    opts.onDragEnd?.(dropped);
  };
  const cancel = () => {
    stop();
    if (!dragging) return;
    cancelDrag();
    opts.onDragEnd?.(false);
  };
  const onMove = (e: PointerEvent) => {
    if (e.pointerId !== start.pointerId) return;
    // The button came up where we couldn't see it (outside the window): treat it as a release here.
    if (dragging && e.buttons === 0 && e.pointerType === "mouse") return finish(e.clientX, e.clientY);
    if (!dragging) {
      if (Math.hypot(e.clientX - start.clientX, e.clientY - start.clientY) < ITEM_DRAG_THRESHOLD) return;
      dragging = true;
      document.documentElement.setAttribute("data-item-dragging", "");
      try {
        // Keeps pointerup coming even when the release happens outside the window.
        el?.setPointerCapture?.(start.pointerId);
      } catch {
        /* the element may be gone */
      }
      window.getSelection?.()?.removeAllRanges();
      opts.onDragStart?.();
    }
    e.preventDefault();
    dragTo(item, "pointer", e.clientX, e.clientY);
  };
  const onUp = (e: PointerEvent) => {
    if (e.pointerId !== start.pointerId) return;
    finish(e.clientX, e.clientY);
  };
  const onCancel = (e: Event) => {
    if (e instanceof PointerEvent && e.pointerId !== start.pointerId) return;
    cancel();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !dragging) return;
    e.preventDefault();
    e.stopPropagation();
    cancel();
  };
  window.addEventListener("pointermove", onMove, true);
  window.addEventListener("pointerup", onUp, true);
  window.addEventListener("pointercancel", onCancel, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", onCancel);
}

/** The click that follows a drag release (sent to the captured source) is not a click on it. */
function swallowNextClick() {
  const eat = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
  };
  window.addEventListener("click", eat, { capture: true, once: true });
  setTimeout(() => window.removeEventListener("click", eat, { capture: true }), 0);
}

/** An OS file drag reported by the host, in CSS pixels relative to the viewport. */
export type FileDragEvent =
  | { type: "enter"; paths: string[]; x: number; y: number }
  | { type: "over"; x: number; y: number }
  | { type: "drop"; paths: string[]; x: number; y: number }
  | { type: "leave" };

/**
 * Route an OS file drag through the zones. `over` carries no paths, so the ones
 * from `enter` are kept. Returns false for a drop that no zone took, so the
 * caller can say where files go.
 */
export function routeFileDrag(e: FileDragEvent): boolean {
  switch (e.type) {
    case "enter":
      dragTo({ kind: "files", paths: e.paths }, "os", e.x, e.y);
      return true;
    case "over": {
      const { item } = useItemDrag.getState();
      dragTo(item?.kind === "files" ? item : { kind: "files", paths: [] }, "os", e.x, e.y);
      return true;
    }
    case "drop":
      return dropAt({ kind: "files", paths: e.paths }, "os", e.x, e.y);
    case "leave":
      cancelDrag();
      return true;
  }
}

/** Tauri reports physical pixels; the page works in CSS pixels. */
export const toCssPixels = (physical: number, dpr: number) => physical / (dpr > 0 ? dpr : 1);
