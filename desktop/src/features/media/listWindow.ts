import { useCallback, useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from "react";

/** Rows drawn beyond the ones in view, on each side. */
const MARGIN = 4;

/**
 * Which items of a long list or grid to draw: the rows in view and a few around them, with the space of the others
 * before and after. Row heights differ (a name on one line or two), so each is measured when drawn and the rest are
 * taken as their average. A scroller with no height (tests, a closed panel) draws everything.
 */
export function useListWindow(scroller: RefObject<HTMLElement | null>, count: number, columns: number, key: string) {
  const rows = Math.ceil(count / columns);
  const seen = useRef({ key, heights: new Map<number, number>() });
  // Another width, sort or filter: what was measured means nothing now.
  if (seen.current.key !== key) seen.current = { key, heights: new Map() };
  const { heights } = seen.current;
  const known = [...heights.values()];
  const average = known.length ? known.reduce((a, b) => a + b, 0) / known.length : 120;
  const topOf = (row: number) => {
    let y = 0;
    for (let r = 0; r < row; r++) y += heights.get(r) ?? average;
    return y;
  };
  const rowAt = (y: number) => {
    let r = 0;
    for (let top = 0; r < rows - 1; r++) if ((top += heights.get(r) ?? average) > y) break;
    return r;
  };
  const latest = useRef((): string => "");
  latest.current = () => {
    const el = scroller.current;
    if (!el) return `0,${Math.min(rows, 12)}`;
    if (!el.clientHeight) return `0,${rows}`;
    return `${Math.max(0, rowAt(el.scrollTop) - MARGIN)},${Math.min(rows, rowAt(el.scrollTop + el.clientHeight) + 1 + MARGIN)}`;
  };
  const changed = useRef(() => {});
  const now = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        changed.current = change;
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
      [scroller, count === 0], // eslint-disable-line react-hooks/exhaustive-deps -- the scroller goes while the list is empty
    ),
    () => latest.current(),
  );
  const [from, to] = now.split(",").map(Number) as [number, number];

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el?.clientHeight) return;
    const items = el.querySelectorAll<HTMLElement>("[data-asset-id]");
    for (let r = from, i = 0; i + columns < items.length; r++, i += columns) {
      const h = items[i + columns]!.offsetTop - items[i]!.offsetTop;
      if (h > 0) heights.set(r, h);
    }
  });

  return {
    from: from * columns,
    to: to * columns,
    before: topOf(from),
    after: topOf(rows) - topOf(to),
    /** Scrolls so item `i` is drawn. In an event handler, within flushSync, it is on the page right after. */
    bring: (i: number) => {
      const el = scroller.current;
      const row = Math.floor(i / columns);
      if (!el || (row >= from && row < to)) return;
      el.scrollTop = topOf(row);
      changed.current();
    },
  };
}
