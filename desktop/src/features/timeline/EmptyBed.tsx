import { useRef } from "react";
import { FileInput, Plus } from "lucide-react";
import { Button } from "../../components/Button";
import { useItemDrag } from "../../app/dnd/itemDrag";
import type { Id } from "../../domain/types";
import { sceneOf } from "../../domain/versions";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./Timeline.module.css";

/**
 * The empty timeline's one bed: Import media (no media yet) or a hint to drag some in, and finished projects as scenes. It sits inside the
 * timeline's drop zone, which takes Media items and OS files and places them at the start.
 */
export function EmptyBed({ hasMedia }: { hasMedia: boolean }) {
  const api = useEditorApi();
  const input = useRef<HTMLInputElement>(null);
  const scenes = useEditor((s) => !!s.project && sceneOf(s.project.id) === null && s.unsupported("importScenes") === null);
  const over = useItemDrag((d) => d.zone === "timeline" && d.verdict?.ok === true);
  // One file goes on the timeline at 0; several are imported for the Media panel (as on Home).
  const placeOne = (r: { imported: { id: Id }[] } | null) => (r?.imported.length === 1 ? api.getState().insertMedia(r.imported[0]!.id, { start: 0 }) : undefined);
  const openPicker = () => {
    if (!api.getState().nativeImport()) return input.current?.click();
    void api.getState().pickAndImport().then(placeOne);
  };
  return (
    <div className={styles.emptyBed} data-over={over || undefined} data-testid="timeline-empty">
      <span className={styles.emptyHint}>{hasMedia ? "Drag media here to start the cut" : "Drop films, sounds or pictures here"}</span>
      <div className={styles.emptyWays}>
        {!hasMedia && (
          <Button variant="primary" onClick={openPicker}>
            <Plus size={15} aria-hidden />
            Import
          </Button>
        )}
        {scenes && (
          <Button onClick={() => api.setState({ sceneImport: true })}>
            <FileInput size={15} aria-hidden />
            Scene from a project…
          </Button>
        )}
      </div>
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
