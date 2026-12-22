import { useCallback, useMemo, useSyncExternalStore, type RefObject } from "react";

/** The part of the timeline to draw, in content px: what is in view and a margin around it. Infinite before it is known. */
export interface Viewport {
  x0: number;
  x1: number;
  y0: number;
  y1: number;
  /** The furthest right the left edge of what is in view can be before this changes. */
  left: number;
}

/** It moves in steps this big, so most scrolling draws nothing new. */
const STEP_X = 400;
const STEP_Y = 160;

const EVERYTHING: Viewport = { x0: -Infinity, x1: Infinity, y0: -Infinity, y1: Infinity, left: Infinity };
/** Until the scroller is on the page: about a screen. */
const FIRST: Viewport = { x0: 0, x1: 4000, y0: 0, y1: 1000, left: STEP_X };

const read = (el: HTMLElement | null) =>
  !el ? "none" : !el.clientHeight ? "all" : [Math.floor(el.scrollLeft / STEP_X), Math.floor(el.scrollTop / STEP_Y), Math.ceil(el.clientWidth / STEP_X), Math.ceil(el.clientHeight / STEP_Y)].join();

/**
 * What of the timeline is in view, following its scroller. `scrollLeft` is where the scroller is about to be put, on a
 * render that changes the zoom. A scroller with no height (tests) shows everything.
 */
export function useViewport(scroller: RefObject<HTMLElement | null>, scrollLeft: number | undefined): Viewport {
  const now = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        const el = scroller.current;
        if (!el) return () => {};
        el.addEventListener("scroll", change, { passive: true });
        const ro = new ResizeObserver(change);
        ro.observe(el);
        return () => {
          el.removeEventListener("scroll", change);
          ro.disconnect();
        };
      },
      [scroller],
    ),
    () => read(scroller.current),
  );
  const step = scrollLeft === undefined ? undefined : Math.floor(scrollLeft / STEP_X);
  // The same object while it covers the same: what is drawn by it isn't drawn again for a clip being dragged.
  return useMemo(() => {
  if (now === "none") return FIRST;
  if (now === "all") return EVERYTHING;
  const [left, top, w, h] = now.split(",").map(Number) as [number, number, number, number];
  const x = step ?? left;
  return { x0: (x - 1) * STEP_X, x1: (x + w + 2) * STEP_X, y0: (top - 1) * STEP_Y, y1: (top + h + 2) * STEP_Y, left: (x + 1) * STEP_X };
  }, [now, step]);
}

/** The items whose [start, end) in px is in view, and the nearest one on each side, so Tab goes on to it. */
export function inView<T>(items: readonly T[], view: Viewport, span: (item: T) => readonly [number, number], keep?: (item: T) => boolean): readonly T[] {
  if (view.x0 === -Infinity) return items;
  let before: T | undefined;
  let after: T | undefined;
  let [b, a] = [-Infinity, Infinity];
  const shown = new Set<T>();
  for (const item of items) {
    const [start, end] = span(item);
    if (end >= view.x0 && start <= view.x1) shown.add(item);
    else if (keep?.(item)) shown.add(item);
    else if (end < view.x0 && start > b) [before, b] = [item, start];
    else if (start > view.x1 && start < a) [after, a] = [item, start];
  }
  if (before) shown.add(before);
  if (after) shown.add(after);
  return shown.size === items.length ? items : items.filter((i) => shown.has(i));
}
