import { useItemDrag, type DragItem } from "./itemDrag";
import styles from "./DragGhost.module.css";

const titleOf = (item: DragItem) => (item.kind === "asset" ? item.label : item.kind === "reference" ? item.target.label : "");

/**
 * The card that follows the pointer during a drag inside the app. It says why a
 * drop would be refused right where the user is looking. OS file drags draw
 * their own cursor, so they show nothing here.
 */
export function DragGhost() {
  const { item, source, x, y, verdict } = useItemDrag();
  if (!item || source !== "pointer") return null;
  const refused = verdict && !verdict.ok ? verdict.reason : null;
  return (
    <div
      className={styles.ghost}
      style={{ transform: `translate(${x + 14}px, ${y + 14}px)` }}
      data-refused={refused ? "" : undefined}
      data-testid="drag-ghost"
      aria-hidden
    >
      {item.kind === "asset" && item.thumbnailUrl && <img src={item.thumbnailUrl} alt="" draggable={false} />}
      <div className={styles.text}>
        <strong>{titleOf(item)}</strong>
        {refused ? <span className={styles.reason}>{refused}</span> : item.kind === "asset" && item.meta && <span>{item.meta}</span>}
      </div>
    </div>
  );
}
