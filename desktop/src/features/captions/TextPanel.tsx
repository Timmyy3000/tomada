import { useState } from "react";
import { CaptionsPanel } from "./CaptionsPanel";
import styles from "./TextPanel.module.css";

const TABS = ["Titles", "Captions"] as const;
type Tab = (typeof TABS)[number];

/** Text (18A), in Media's place while the T tool is selected: Titles and Captions, with a 2 px underline tab. */
export function TextPanel() {
  const [tab, setTab] = useState<Tab>("Captions");
  return (
    <div className={styles.panel}>
      <div role="tablist" aria-label="Text kinds" className={styles.tabs}>
        {TABS.map((t) => (
          <button key={t} id={`text-tab-${t}`} type="button" role="tab" aria-selected={t === tab} aria-controls={`text-panel-${t}`} className={styles.tab} onClick={() => setTab(t)}>
            {t}
          </button>
        ))}
      </div>
      <div id={`text-panel-${tab}`} role="tabpanel" aria-labelledby={`text-tab-${tab}`} className={styles.body}>
        {tab === "Captions" ? <CaptionsPanel /> : <p className={styles.note}>Titles come in a later update.</p>}
      </div>
    </div>
  );
}
