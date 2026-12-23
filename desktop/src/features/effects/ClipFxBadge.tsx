import { memo } from "react";
import { Sparkles } from "lucide-react";
import { effectName, effectsOf } from "../../domain/effects";
import type { Clip } from "../../domain/types";
import styles from "./ClipFxBadge.module.css";

/**
 * The mark for a clip's switched-on effects (17B), at the end of its name's row, with their names in its tooltip.
 * Bypassed-only stacks show nothing, since the picture is unchanged; what is animated shows by the arrow of its track.
 * Memoised on the clip object, so playback ticks never re-render it.
 */
export const ClipFxBadge = memo(function ClipFxBadge({ clip }: { clip: Clip }) {
  const effects = [...new Set(effectsOf(clip).filter((e) => !e.bypass).map(effectName))];
  if (!effects.length) return null;
  return (
    <span className={styles.mark} title={`${effects.join(", ")}. Select the clip to edit them in Properties.`}>
      <Sparkles size={11} aria-hidden />
      <span className="visually-hidden">{effects.join(", ")}</span>
    </span>
  );
});
