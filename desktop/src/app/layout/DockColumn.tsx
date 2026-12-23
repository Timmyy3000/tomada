import { Fragment, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { PointerReadout } from "../../components/PointerReadout";
import { Splitter } from "../../components/Splitter";
import { useDockDrag } from "./drag";
import { PANEL_LABEL } from "./panels";
import { StackView } from "./StackView";
import { useLayout } from "./store";
import { STACK, type Layout, type PanelId, type Side } from "./types";
import { fitStackHeights, moveStackDivider, shownStacks, stackMinHeight, type DockDest } from "./model";
import styles from "./DockColumn.module.css";

export { shownStacks };

/**
 * The stacks of one column, top to bottom, with a divider between each pair. Stored shares are
 * kept; rendering clamps them so every stack keeps its minimum height (largest minimum of its
 * tabs). Moving a divider takes space from the nearest stacks on the far side, each down to its
 * minimum, previews locally and writes shares on release; double-click or Enter evens out the
 * pair. Fills its grid area.
 */
export function DockColumn({ side, onCollapse }: { side: Side; onCollapse: (side: Side) => void }) {
  const column = useLayout((s) => s.layout[side]);
  const shown = shownStacks(column);
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  // A live divider drag: the divider's index (below shown stack n) and the top part's height in px.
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

  const stacks = shown.map((i) => column.stacks[i]!);
  const shares = stacks.map((s) => s.share ?? 1);
  const mins = stacks.map(stackMinHeight);
  const heights = fitStackHeights(shares, mins, height);
  const overflows = height > 0 && mins.reduce((a, b) => a + b, 0) + STACK.divider * (mins.length - 1) > height;
  const rendered = live ? moveStackDivider(heights, mins, live.n, live.px) : heights;
  /** Height of stacks 0..n with the dividers between them: a divider's position. */
  const topOf = (h: number[], n: number) => h.slice(0, n + 1).reduce((a, b) => a + b, 0) + STACK.divider * n;
  const write = (next: number[]) => {
    const total = next.reduce((a, b) => a + b, 0);
    if (!(total > 0)) return;
    const all = column.stacks.map((s) => s.share ?? 1 / column.stacks.length);
    const shownTotal = shown.reduce((a, i) => a + all[i]!, 0);
    shown.forEach((i, k) => (all[i] = (next[k]! / total) * shownTotal));
    useLayout.getState().setShares(side, all);
  };

  return (
    <div ref={ref} className={styles.column} data-dock-column={side} data-overflow={overflows || undefined}>
      {shown.map((i, n) => {
        const stack = column.stacks[i]!;
        const below = n + 1 < stacks.length ? stacks[n + 1]! : null;
        const min = mins.slice(0, n + 1).reduce((a, b) => a + b, 0) + STACK.divider * n;
        const max = height - mins.slice(n + 1).reduce((a, b) => a + b, 0) - STACK.divider * (stacks.length - n - 1);
        return (
          <Fragment key={`${i}:${stack.tabs[0]}`}>
            <StackView
              side={side}
              stackIndex={i}
              stack={stack}
              first={n === 0}
              // Unmeasured (first paint, tests without layout): fall back to flexing by share.
              style={height > 0 ? { flex: "none", height: rendered[n] } : { flex: `${shares[n]} 1 0`, minHeight: mins[n] }}
              onCollapse={onCollapse}
            />
            {below && (
              <Splitter
                className={styles.divider}
                orientation="horizontal"
                label={`Resize ${PANEL_LABEL[stack.active]} and ${PANEL_LABEL[below.active]}`}
                value={Math.round(topOf(heights, n))}
                min={Math.round(min)}
                max={Math.round(Math.max(min, max))}
                direction={1}
                onPreview={(px) => setLive(px === null ? null : { n, px })}
                onCommit={(px) => write(moveStackDivider(heights, mins, n, px))}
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

const COUNT = ["", "one tab", "two tabs", "three tabs"];
/** Where the panel in the hand would go, in words. */
function placeOf(layout: Layout, panel: PanelId, dest: DockDest): string {
  if (dest.kind === "column") return dest.side === "left" ? "On the left" : "On the right";
  const there = layout[dest.side].stacks[dest.stackIndex]!;
  if (dest.kind === "tab") return `One panel, ${COUNT[there.tabs.filter((t) => t !== panel).length + 1]}`;
  // Split off from its own group, it stands beside what is left of that.
  const beside = there.active === panel ? there.tabs.find((t) => t !== panel) : there.active;
  return `${dest.edge === "top" ? "Above" : "Below"} ${PANEL_LABEL[beside ?? panel]}`;
}

/** Ghost, destination preview and drop strips for empty columns, above everything while dragging. */
export function DockDragLayer() {
  const drag = useDockDrag((s) => s.drag);
  const layout = useLayout((s) => s.layout);
  if (!drag) return null;
  const strip = (side: Side) =>
    shownStacks(layout[side]).length === 0 ? (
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
      <div className={styles.ghost} style={{ transform: `translate(calc(${drag.x + 17}px - 100%), ${drag.y - 24}px)` }}>
        {PANEL_LABEL[drag.panel]}
      </div>
      {drag.dest && (
        <PointerReadout x={drag.x} y={drag.y + 6} detail={drag.dest.kind === "split" && "Esc puts it back"}>
          {placeOf(layout, drag.panel, drag.dest)}
        </PointerReadout>
      )}
    </div>,
    document.body,
  );
}
