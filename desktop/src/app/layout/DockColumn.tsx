import { createPortal } from "react-dom";
import type { RailTool } from "../../state/store";
import { useDockDrag } from "./drag";
import { PANEL_LABEL } from "./panels";
import { StackView } from "./StackView";
import { useLayout } from "./store";
import type { Column, Side } from "./types";
import styles from "./DockColumn.module.css";

/**
 * Stack indices this column shows. A collapsed column shows none. Media alone in a stack also
 * needs its rail tool selected, as before docking existed.
 */
export function shownStacks(column: Column, railTool: RailTool): number[] {
  if (column.collapsed) return [];
  return column.stacks.flatMap((s, i) => (s.tabs.length === 1 && s.tabs[0] === "media" && railTool !== "media" ? [] : [i]));
}

/** The stacks of one column, top to bottom, sized by their shares. Fills its grid area. */
export function DockColumn({ side, railTool, onCollapse }: { side: Side; railTool: RailTool; onCollapse: (side: Side) => void }) {
  const column = useLayout((s) => s.layout[side]);
  const shown = shownStacks(column, railTool);
  return (
    <div className={styles.column} data-dock-column={side}>
      {shown.map((i, n) => {
        const stack = column.stacks[i]!;
        return <StackView key={`${i}:${stack.tabs[0]}`} side={side} stackIndex={i} stack={stack} first={n === 0} style={{ flex: `${stack.share ?? 1} 1 0` }} onCollapse={onCollapse} />;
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
          style={{ left: drag.preview.left, top: drag.preview.top, width: drag.preview.width, height: drag.preview.height }}
        />
      )}
      <div className={styles.ghost} style={{ transform: `translate(${drag.x + 12}px, ${drag.y + 12}px)` }}>
        {PANEL_LABEL[drag.panel]}
      </div>
    </div>,
    document.body,
  );
}
