import { useEffect, useState } from "react";
import { Tabs } from "../../components/Tabs";
import { useEditor } from "../../state/store";
import styles from "./EffectsPanel.module.css";
import { EffectsTool } from "./EffectsTool";
import { MotionTool } from "./MotionTool";
import { TransitionsTool } from "./TransitionsTool";

export { filterTarget, isPictureClip } from "./parts";

const TOOLS = { Filters: EffectsTool, Transitions: TransitionsTool, Motion: MotionTool };
type Tab = keyof typeof TOOLS;

/** Effects, Transitions and Motion behind one button of the rail, until each has its own there. */
export function EffectsPanel() {
  const project = useEditor((s) => s.project);
  const selectedCut = useEditor((s) => s.selectedCut);
  const selectedTransitionId = useEditor((s) => s.selectedTransitionId);
  const [tab, setTab] = useState<Tab>("Filters");
  // A + on a cut, or a dissolve picked or just applied, opens Transitions (17C).
  useEffect(() => {
    if (selectedCut || selectedTransitionId) setTab("Transitions");
  }, [selectedCut, selectedTransitionId]);
  if (!project) return null;
  const Shown = TOOLS[tab];
  return (
    <div className={styles.panel}>
      <div className={styles.tabs}>
        <Tabs id="effects" label="Effect kinds" value={tab} onChange={setTab} options={(Object.keys(TOOLS) as Tab[]).map((t) => ({ value: t, label: t }))} />
      </div>
      <div id={`effects-panel-${tab}`} role="tabpanel" aria-label={tab} className={styles.tool}>
        <Shown />
      </div>
    </div>
  );
}
