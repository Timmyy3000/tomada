import { useCallback, useLayoutEffect, useState, type RefObject } from "react";

/** A media row is 56 px tall with a 2 px gap: one row every 58 px. */
export const ROW_HEIGHT = 56;
export const ROW_PITCH = 58;
/** Rows drawn above and below the visible ones, so fast scrolling doesn't show blanks. */
export const OVERSCAN = 8;
/** Assumed viewport before the list is measured (and in tests, where nothing has a size). */
const FALLBACK_VIEWPORT = 1000;

/** The half-open range of rows to draw for a scroll position. */
export function rowRange(scrollTop: number, viewport: number, count: number, pitch = ROW_PITCH, overscan = OVERSCAN): [number, number] {
  const first = Math.floor(Math.max(0, scrollTop) / pitch);
  const last = Math.ceil((Math.max(0, scrollTop) + viewport) / pitch);
  return [Math.max(0, first - overscan), Math.min(count, last + overscan)];
}

/**
 * Windowing for a fixed-pitch list: only rows near the viewport are drawn.
 * Returns the range plus `scrollToRow`, which brings a row into view (the
 * nearest edge, like `scrollIntoView({ block: "nearest" })`).
 */
export function useRowWindow(ref: RefObject<HTMLElement | null>, count: number) {
  const [view, setView] = useState({ top: 0, height: FALLBACK_VIEWPORT });

  const measure = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    const height = el.clientHeight || FALLBACK_VIEWPORT;
    const top = el.scrollTop;
    setView((v) => {
      // Only a change of the drawn range re-renders.
      const [a, b] = rowRange(v.top, v.height, count);
      const [c, d] = rowRange(top, height, count);
      return a === c && b === d && v.height === height ? v : { top, height };
    });
  }, [ref, count]);

  useLayoutEffect(() => {
    measure();
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [measure, ref]);

  const scrollToRow = useCallback(
    (index: number) => {
      const el = ref.current;
      if (!el) return;
      const height = el.clientHeight || FALLBACK_VIEWPORT;
      const top = index * ROW_PITCH;
      const bottom = top + ROW_HEIGHT;
      if (top < el.scrollTop) el.scrollTop = top;
      else if (bottom > el.scrollTop + height) el.scrollTop = bottom - height;
      measure();
    },
    [ref, measure],
  );

  const [start, end] = rowRange(view.top, view.height, count);
  return { start, end, onScroll: measure, scrollToRow, totalHeight: Math.max(0, count * ROW_PITCH - (ROW_PITCH - ROW_HEIGHT)) };
}
