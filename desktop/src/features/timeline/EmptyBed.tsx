import { useRef } from "react";
import { Plus } from "lucide-react";
import { Button } from "../../components/Button";
import { useItemDrag } from "../../app/dnd/itemDrag";
import type { Id } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { RULER_HEIGHT } from "./timelineMath";
import styles from "./Timeline.module.css";

/**
 * The empty timeline's one bed: Import media (no media yet) or a hint to drag some in. It sits inside the
 * timeline's drop zone, which takes Media items and OS files and places them at the start.
 */
export function EmptyBed({ left, width, hasMedia }: { left: number; width: number; hasMedia: boolean }) {
  const api = useEditorApi();
  const input = useRef<HTMLInputElement>(null);
  const over = useItemDrag((d) => d.zone === "timeline" && d.verdict?.ok === true);
  // One file goes on the timeline at 0; several are imported for the Media panel (as on Home).
  const placeOne = (r: { imported: { id: Id }[] } | null) => (r?.imported.length === 1 ? api.getState().insertMedia(r.imported[0]!.id, { start: 0 }) : undefined);
  const openPicker = () => {
    if (!api.getState().nativeImport()) return input.current?.click();
    void api.getState().pickAndImport().then(placeOne);
  };
  return (
    <div className={styles.emptyBed} style={{ left, width, top: RULER_HEIGHT }} data-over={over || undefined} data-testid="timeline-empty">
      {hasMedia ? (
        <span className={styles.emptyHint}>Drag media here to start the cut</span>
      ) : (
        <>
          <Button variant="primary" className={styles.importBtn} onClick={openPicker}>
            <Plus size={16} aria-hidden />
            Import media
          </Button>
          <span className={styles.emptyHint}>or drop files here</span>
        </>
      )}
      <input
        ref={input}
        type="file"
        multiple
        accept="video/*,audio/*,image/*"
        hidden
        onChange={(e) => {
          const files = Array.from(e.currentTarget.files ?? []);
          e.currentTarget.value = "";
          if (files.length) void api.getState().importFiles(files).then(placeOne);
        }}
      />
    </div>
  );
}
