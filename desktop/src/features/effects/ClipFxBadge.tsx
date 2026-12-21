import { memo } from "react";
import type { Clip } from "../../domain/types";
import styles from "./ClipFxBadge.module.css";

/**
 * "fx" on a timeline clip that has an effect switched on (17B). Bypassed-only stacks show nothing,
 * since the picture is unchanged. ClipView mounts it after the clip name. Memoised on the clip object,
 * so playback ticks never re-render it.
 */
export const ClipFxBadge = memo(function ClipFxBadge({ clip }: { clip: Clip }) {
  if (!clip.effects?.some((e) => !e.bypass)) return null;
  return (
    <span className={styles.badge} title="Has effects. Select the clip to edit them in Properties.">
      fx
    </span>
  );
});
