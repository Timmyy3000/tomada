import { Fragment, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Splitter } from "../../components/Splitter";
import { STACK_DIVIDER } from "./room";
import type { RailTool } from "../../state/store";
import { useDockDrag } from "./drag";
import { PANEL_LABEL } from "./panels";
import { StackView } from "./StackView";
import { useLayout } from "./store";
import { LIMITS, type Side } from "./types";
import { shownStacks } from "./model";
import styles from "./DockColumn.module.css";

export { shownStacks };

/** Heights each shown stack gets: shares of the column, less the dividers between them. */
function stackHeights(shares: number[], columnHeight: number): number[] {
  const room = Math.max(0, columnHeight - STACK_DIVIDER * (shares.length - 1));
  const total = shares.reduce((a, b) => a + b, 0) || 1;
  return shares.map((s) => (room * s) / total);
}

/**
 * The stacks of one column, top to bottom, sized by their shares, with a divider between each
 * pair. A divider drag previews locally and writes shares on release; double-click or Enter
 * evens out the pair. Fills its grid area.
 */
export function DockColumn({ side, railTool, onCollapse }: { side: Side; railTool: RailTool; onCollapse: (side: Side) => void }) {
  const column = useLayout((s) => s.layout[side]);
  const shown = shownStacks(column, railTool);
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  // A live divider drag: the pair's top stack index (in `shown`) and its height in px.
  const [live, setLive] = useState<{ n: number; px: number } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setHeight(el.getBoundingClientRect().height);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const shares = shown.map((i) => column.stacks[i]!.share ?? 1);
  const heights = stackHeights(shares, height);
  /** Shares for the shown stacks after giving the pair at n a top height of px. */
  const pairShares = (n: number, px: number) => {
    const total = shares.reduce((a, b) => a + b, 0);
    const pair = shares[n]! + shares[n + 1]!;
    const room = heights[n]! + heights[n + 1]!;
    const top = room > 0 ? (pair * px) / room : pair / 2;
    return shares.map((s, k) => (k === n ? top : k === n + 1 ? pair - top : s)).map((s) => s / total);
  };
  const effective = live ? pairShares(live.n, live.px) : shares;
  const write = (next: number[]) => {
    // Shares of stacks that are not shown (Media hidden behind another rail tool) stay as they are.
    const all = column.stacks.map((s) => s.share ?? 1 / column.stacks.length);
    const shownTotal = shown.reduce((a, i) => a + all[i]!, 0);
    shown.forEach((i, k) => (all[i] = next[k]! * shownTotal));
    useLayout.getState().setShares(side, all);
  };

  return (
    <div ref={ref} className={styles.column} data-dock-column={side}>
      {shown.map((i, n) => {
        const stack = column.stacks[i]!;
        const below = shown[n + 1] !== undefined ? column.stacks[shown[n + 1]!]! : null;
        const pairRoom = below ? heights[n]! + heights[n + 1]! : 0;
        return (
          <Fragment key={`${i}:${stack.tabs[0]}`}>
            <StackView
              side={side}
              stackIndex={i}
              stack={stack}
              first={n === 0}
              style={{ flex: `${effective[n]} 1 0`, minHeight: LIMITS.stack.minHeight }}
              onCollapse={onCollapse}
            />
            {below && (
              <Splitter
                className={styles.divider}
                orientation="horizontal"
                label={`Resize ${PANEL_LABEL[stack.active]} and ${PANEL_LABEL[below.active]}`}
                value={heights[n]!}
                min={LIMITS.stack.minHeight}
                max={Math.max(LIMITS.stack.minHeight, pairRoom - LIMITS.stack.minHeight)}
                direction={1}
                onPreview={(px) => setLive(px === null ? null : { n, px })}
                onCommit={(px) => write(pairShares(n, px))}
                onToggle={() => {
                  const even = (shares[n]! + shares[n + 1]!) / 2;
                  write(shares.map((s, k) => (k === n || k === n + 1 ? even : s)));
                }}
              />
            )}
          </Fragment>
        );
      })}
    </div>
  );
}

/** Ghost, destination preview and drop strips for empty columns, above everything while dragging. */
export function DockDragLayer({ railTool }: { railTool: RailTool }) {
  const drag = useDockDrag((s) => s.drag);
  const layout = useLayout((s) => s.layout);
  if (!drag) return null;
  const strip = (side: Side) =>
    shownStacks(layout[side], railTool).length === 0 ? (
      <div
        key={side}
        className={styles.strip}
        data-side={side}
        data-dock-strip={side}
        data-active={(drag.dest?.kind === "column" && drag.dest.side === side) || undefined}
      >
        <span>Dock {side}</span>
      </div>
    ) : null;
  return createPortal(
    <div className={styles.layer} aria-hidden>
      {strip("left")}
      {strip("right")}
      {drag.preview && (
        <div
          className={styles.preview}
          data-dock-preview
          data-kind={drag.dest?.kind}
          data-refused={drag.refused ? "" : undefined}
          style={{ left: drag.preview.left, top: drag.preview.top, width: drag.preview.width, height: drag.preview.height }}
        >
          {drag.refused && <span className={styles.refusal}>{drag.refused}</span>}
        </div>
      )}
      <div className={styles.ghost} style={{ transform: `translate(${drag.x + 12}px, ${drag.y + 12}px)` }}>
        {PANEL_LABEL[drag.panel]}
      </div>
    </div>,
    document.body,
  );
}
