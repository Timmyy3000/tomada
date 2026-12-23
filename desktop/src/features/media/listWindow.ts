import { useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";

/** Rows drawn beyond the ones in view, on each side. */
const MARGIN = 4;
/** A row's height before any is measured (px). */
const GUESS = 120;

type Range = readonly [from: number, to: number];

/**
 * Which items of a long list or grid to draw: the rows in view and a few around them, with the space of the others
 * before and after. Row heights differ (a name on one line or two), so each is measured when drawn; the rest are taken
 * as the average of the first ones measured, which then stays, or every row would move with each one measured.
 * A scroller with no height (tests, a closed panel) draws everything.
 *
 * `key` is which items, in which order. `shape` is how they are laid out (view, width): with another, the item at the
 * top stays there, and so it does in a new scroller, as when the panel comes back.
 */
export function useListWindow(count: number, columns: number, key: string, shape: string) {
  const rows = Math.ceil(count / columns);
  const scroller = useRef<HTMLElement | null>(null);
  // The element on the page now: it is another one after a visit to another panel, and none while the list is empty.
  const [el, setEl] = useState<HTMLElement | null>(null);
  const attach = useCallback((node: HTMLElement | null) => {
    scroller.current = node;
    setEl(node);
  }, []);

  const measured = useRef({ of: "", heights: new Map<number, number>(), average: 0, least: GUESS });
  const of = `${key}/${shape}`;
  if (measured.current.of !== of) measured.current = { of, heights: new Map(), average: 0, least: GUESS };
  const m = measured.current;
  const heightOf = (row: number) => m.heights.get(row) ?? (m.average || GUESS);
  const topOf = (row: number) => {
    let y = 0;
    for (let r = 0; r < row; r++) y += heightOf(r);
    return y;
  };
  /** The first and last row in view at `top`, by the heights known now. Those not measured may be as low as any so far. */
  const inView = (top: number, height: number): Range => {
    let first = 0;
    let y = 0;
    while (first < rows - 1 && y + heightOf(first) <= top) y += heightOf(first++);
    let last = first;
    for (y += heightOf(first); last < rows - 1 && y < top + height; ) y += m.heights.get(++last) ?? m.least;
    return [first, last];
  };
  const around = (top: number, height: number): Range => {
    const [first, last] = inView(top, height);
    return [Math.max(0, first - MARGIN), Math.min(rows, last + 1 + MARGIN)];
  };
  const wanted = (): Range => {
    const at = scroller.current;
    if (!at) return [0, Math.min(rows, 12)];
    return at.clientHeight ? around(at.scrollTop, at.clientHeight) : [0, rows];
  };

  /** The item at the top of the view and how far it is scrolled past, to put it back there. */
  const top = useRef({ item: 0, past: 0 });
  const placing = useRef(false);
  const placed = useRef<{ el: HTMLElement | null; shape: string }>({ el: null, shape });
  const kept = useRef<{ key: string; shape: string; rows: number; range: Range } | null>(null);
  if (kept.current?.key !== key || kept.current.rows !== rows || kept.current.shape !== shape) {
    const same = kept.current?.key === key && kept.current.shape !== shape;
    const height = scroller.current?.clientHeight;
    kept.current = { key, shape, rows, range: same && height ? around(topOf(Math.floor(top.current.item / columns)), height) : wanted() };
    if (!same && kept.current.range[0] === 0) top.current = { item: 0, past: 0 };
  }
  const latest = useRef({ wanted, inView, topOf, rows, columns });
  latest.current = { wanted, inView, topOf, rows, columns };
  const note = (at: HTMLElement) => {
    const l = latest.current;
    const [first] = l.inView(at.scrollTop, at.clientHeight);
    top.current = { item: first * l.columns, past: at.scrollTop - l.topOf(first) };
  };
  const tell = useRef(() => {});
  const draw = (range: Range) => {
    kept.current!.range = range;
    tell.current();
  };

  /*
   * Worked out when the list scrolls or changes size, and then only when what is drawn no longer covers what is in view
   * with a row to spare. Drawing other rows moves the list by a fraction of a pixel, which at the edge of a row asks
   * for the ones before again: without that it goes round without end.
   */
  const [from, to] = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        tell.current = change;
        if (!el) return () => {};
        const moved = () => {
          if (placing.current) return;
          const [a, b] = kept.current!.range;
          const [x, y] = latest.current.wanted();
          if (el.clientHeight) note(el);
          const [first, last] = el.clientHeight ? latest.current.inView(el.scrollTop, el.clientHeight) : [x, y - 1];
          const covers = (a === 0 || a < first) && (b === latest.current.rows || b > last + 1);
          if (covers && b - a <= y - x + 2 * MARGIN) return;
          kept.current!.range = [x, y];
          change();
        };
        el.addEventListener("scroll", moved, { passive: true });
        const ro = new ResizeObserver(moved);
        ro.observe(el);
        moved();
        return () => {
          el.removeEventListener("scroll", moved);
          ro.disconnect();
        };
      },
      [el], // eslint-disable-line react-hooks/exhaustive-deps -- everything else is read as it is then
    ),
    () => kept.current!.range,
  );

  useLayoutEffect(() => {
    const at = scroller.current;
    if (!at?.clientHeight || !rows) return;
    const items = at.querySelectorAll<HTMLElement>("[data-asset-id], [data-row]");
    for (let r = from, i = 0; i + columns < items.length; r++, i += columns) {
      const h = items[i + columns]!.offsetTop - items[i]!.offsetTop;
      if (h > 0) m.heights.set(r, h);
    }
    const first = !m.average && m.heights.size > 0;
    if (first) m.average = [...m.heights.values()].reduce((a, b) => a + b, 0) / m.heights.size;
    m.least = Math.min(m.average || GUESS, ...m.heights.values());

    if (placed.current.el !== at || placed.current.shape !== shape) {
      placed.current = { el: at, shape };
      placing.current = true;
    }
    if (placing.current) {
      const row = Math.min(rows - 1, Math.floor(top.current.item / columns));
      if (row < from || row >= to) return draw(around(topOf(row), at.clientHeight));
      // With the average known the rows before it take another room: it is put in its place once more then.
      if (first) return draw([from, to]);
      at.scrollTop = topOf(row) + Math.min(top.current.past, heightOf(row) - 1);
      placing.current = false;
    }
    // Measuring moves no row above the ones drawn, so what is in view starts among them. Rows lower than taken can leave
    // the end of the view empty: then straight to all it takes, by the lowest seen.
    const [a, b] = inView(at.scrollTop, at.clientHeight);
    note(at);
    if (a < from || b >= to) draw(wanted());
    else if (first) draw([from, to]);
  });

  return {
    /** The scroller, for its `ref` and to read. */
    attach,
    scroller,
    from: from * columns,
    to: to * columns,
    before: topOf(from),
    after: topOf(rows) - topOf(to),
    /** Scrolls so item `i` is drawn. In an event handler, within flushSync, it is on the page right after. */
    bring: (i: number) => {
      const at = scroller.current;
      const row = Math.floor(i / columns);
      if (!at || (row >= from && row < to)) return;
      at.scrollTop = topOf(row);
      draw(latest.current.wanted());
    },
  };
}
