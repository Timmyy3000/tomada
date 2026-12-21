import type { Clip } from "../../domain/types";
import styles from "./FxBadge.module.css";

/**
 * "fx" on a timeline clip that has an effect switched on (17B). Bypassed-only stacks show nothing,
 * since the picture is unchanged. Mounted by ClipView after the clip name.
 */
export function FxBadge({ clip }: { clip: Clip }) {
  if (!clip.effects?.some((e) => !e.bypass)) return null;
  return (
    <span className={styles.badge} title="Has effects. Select the clip to edit them in Properties.">
      fx
    </span>
  );
}
