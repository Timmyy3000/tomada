import { Chip } from "../../components/Chip";
import { PointerReadout } from "../../components/PointerReadout";
import { TargetIcon } from "../../features/agent/shared";
import { useEditor } from "../../state/store";
import { useItemDrag } from "./itemDrag";
import styles from "./DragGhost.module.css";

/**
 * What follows the pointer during a drag inside the app: a file's picture, or the chip a reference will be. Why a drop
 * would be refused stands beside it, right where the person is looking. OS file drags draw their own cursor, so they
 * show nothing here.
 */
export function DragGhost() {
  const { item, source, x, y, verdict } = useItemDrag();
  const project = useEditor((s) => s.project);
  if (!item || source !== "pointer" || item.kind === "files") return null;
  const picture = item.kind === "asset" ? item.thumbnailUrl : undefined;
  return (
    <>
      <div className={styles.ghost} data-picture={picture ? "" : undefined} style={{ transform: picture ? `translate(${x + 4}px, ${y + 6}px)` : `translate(calc(${x + 14}px - 100%), ${y - 20}px)` }} data-testid="drag-ghost" aria-hidden>
        {picture ? (
          <img src={picture} alt="" draggable={false} />
        ) : (
          <Chip icon={item.kind === "reference" ? <TargetIcon target={item.target} project={project} size={14} /> : undefined}>{item.kind === "reference" ? item.target.label : item.label}</Chip>
        )}
      </div>
      {verdict && !verdict.ok && (
        <PointerReadout x={picture ? x + 38 : x} y={y} warn>
          {verdict.reason}
        </PointerReadout>
      )}
    </>
  );
}
