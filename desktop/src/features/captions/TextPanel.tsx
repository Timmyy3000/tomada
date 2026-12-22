import { CaptionsPanel } from "./CaptionsPanel";
import styles from "./TextPanel.module.css";

/** Captions, in Media's place while it is chosen in the rail. */
export function TextPanel() {
  return (
    <div className={styles.panel}>
      <div className={styles.body}>
        <CaptionsPanel />
      </div>
    </div>
  );
}
