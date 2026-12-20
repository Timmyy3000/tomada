import { FlaskConical } from "lucide-react";
import styles from "./DemoBadge.module.css";

const EXPLAIN = "Sample projects in the browser. Edits stay in memory, nothing is saved to disk, no agent is connected and nothing is exported.";

/** Says plainly that what's on screen is sample data, not the engine. */
export function DemoBadge({ detail }: { detail?: string }) {
  return (
    <span className={styles.demo} title={EXPLAIN} role="note" aria-label={`Demo mode. ${EXPLAIN}`}>
      <FlaskConical size={14} aria-hidden /> Demo mode
      {detail && <span className={styles.detail}>· {detail}</span>}
    </span>
  );
}
