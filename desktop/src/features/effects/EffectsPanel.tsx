import { useEditor, type RailTool } from "../../state/store";
import styles from "./EffectsPanel.module.css";
import { EffectsTool } from "./EffectsTool";
import { MotionTool } from "./MotionTool";
import { TransitionsTool } from "./TransitionsTool";

const TOOLS: Partial<Record<RailTool, () => React.ReactNode>> = { effects: EffectsTool, transitions: TransitionsTool, motion: MotionTool };

/** Effects, Transitions or Motion, in Media's place while it is chosen in the rail. */
export function EffectsPanel() {
  const Shown = useEditor((s) => (s.project ? TOOLS[s.railTool] : undefined));
  return (
    Shown && (
      <div className={styles.panel}>
        <Shown />
      </div>
    )
  );
}
