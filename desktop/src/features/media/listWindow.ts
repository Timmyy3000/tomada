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
  /** The rows for where the list is scrolled to, by the heights known now. */
  const wanted = (): readonly [number, number] => {
    const el = scroller.current;
    if (!el) return [0, Math.min(rows, 12)];
    if (!el.clientHeight) return [0, rows];
    return [Math.max(0, rowAt(el.scrollTop) - MARGIN), Math.min(rows, rowAt(el.scrollTop + el.clientHeight) + 1 + MARGIN)];
  };
  const latest = useRef(wanted);
  latest.current = wanted;
  const last = useRef(rows);
  last.current = rows;
  /*
   * Worked out when the list scrolls, changes size or is another one, and then only when what is drawn no longer covers
   * what is in view with a row to spare. Drawing other rows measures them and moves the list by a fraction of a pixel,
   * which at the edge of a row asks for the ones before again: without that it goes round without end.
   */
  const kept = useRef<{ key: string; rows: number; range: readonly [number, number] } | null>(null);
  if (kept.current?.key !== key || kept.current.rows !== rows) kept.current = { key, rows, range: wanted() };
  const tell = useRef(() => {});
  const range = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        tell.current = change;
        const moved = () => {
          const [from, to] = latest.current();
          const [a, b] = kept.current!.range;
          // `from` and `to` are MARGIN rows out from what is in view, or the list's ends.
          const covers = (a === 0 || a < from + MARGIN) && (b === last.current || b > to - MARGIN);
          if (covers && b - a <= to - from + 2 * MARGIN) return;
          kept.current!.range = [from, to];
          change();
        };
        const el = scroller.current;
        if (!el) return () => {};
        el.addEventListener("scroll", moved, { passive: true });
        const ro = new ResizeObserver(moved);
        ro.observe(el);
        moved();
        return () => {
          el.removeEventListener("scroll", moved);
          ro.disconnect();
        };
      },
      [scroller, count === 0], // eslint-disable-line react-hooks/exhaustive-deps -- the scroller goes while the list is empty
    ),
    () => kept.current!.range,
  );
  const [from, to] = range;

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el?.clientHeight) return;
    const items = el.querySelectorAll<HTMLElement>("[data-asset-id]");
    for (let r = from, i = 0; i + columns < items.length; r++, i += columns) {
      const h = items[i + columns]!.offsetTop - items[i]!.offsetTop;
      if (h > 0) heights.set(r, h);
    }
    // The rows turned out shorter than taken, and don't fill the view: more of them. Only ever more, so this ends.
    const [first, end] = [items[0], items[items.length - 1]];
    if (!first || !end || !heights.size) return;
    const lacksAbove = from > 0 && first.offsetTop > el.scrollTop;
    const lacksBelow = to < rows && end.offsetTop < el.scrollTop + el.clientHeight;
    if (!lacksAbove && !lacksBelow) return;
    kept.current!.range = [lacksAbove ? Math.max(0, from - MARGIN) : from, lacksBelow ? Math.min(rows, to + MARGIN) : to];
    tell.current();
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
      kept.current!.range = latest.current();
      tell.current();
    },
  };
}
