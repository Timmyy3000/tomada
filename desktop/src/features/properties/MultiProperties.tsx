import { Trash2 } from "lucide-react";
import { Button } from "../../components/Button";
import { clipEnd } from "../../domain/edits";
import { formatTimecode } from "../../domain/time";
import type { Clip, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { Row } from "./parts";
import styles from "./PropertiesPanel.module.css";

export function MultiProperties({ project, clips, count }: { project: Project; clips: Clip[]; count: number }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  const start = Math.min(...clips.map((c) => c.start));
  const end = Math.max(...clips.map(clipEnd));
  return (
    <>
      <header className={styles.header}>
        <h2 className={styles.name}>{count} clips selected</h2>
      </header>
      <section className={styles.section}>
        <dl className={styles.list}>
          <Row label="From">
            <span className={styles.tc}>{formatTimecode(start, fps)}</span>
          </Row>
          <Row label="To">
            <span className={styles.tc}>{formatTimecode(end, fps)}</span>
          </Row>
          <Row label="Total span">
            <span className={styles.tc}>{formatTimecode(end - start, fps)}</span>
          </Row>
        </dl>
      </section>
      <div className={styles.actions}>
        <Button compact onClick={() => void api.getState().edit({ type: "delete", clipIds: clips.map((c) => c.id) }, `Deleted ${count} clips`, `Delete ${count} clips`)}>
          <Trash2 size={16} aria-hidden />
          Delete clips
        </Button>
      </div>
    </>
  );
}
