import { useState } from "react";
import { Tabs } from "../../components/Tabs";
import { CaptionsPanel } from "./CaptionsPanel";
import styles from "./TextPanel.module.css";
import { TitlesPanel } from "./TitlesPanel";

const TABS = ["Titles", "Captions"] as const;
type Tab = (typeof TABS)[number];

/** Text (18A), in Media's place while the T tool is selected: Titles and Captions. The rail can also open each by itself. */
export function TextPanel() {
  const [tab, setTab] = useState<Tab>("Captions");
  return (
    <div className={styles.panel}>
      <div className={styles.tabs}>
        <Tabs id="text" label="Text kinds" value={tab} onChange={setTab} options={TABS.map((t) => ({ value: t, label: t }))} />
      </div>
      <div id={`text-panel-${tab}`} role="tabpanel" aria-label={tab} className={styles.body}>
        {tab === "Captions" ? <CaptionsPanel /> : <TitlesPanel />}
      </div>
    </div>
  );
}
