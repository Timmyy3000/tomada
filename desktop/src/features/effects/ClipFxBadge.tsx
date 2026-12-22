import { memo } from "react";
import { Sparkles } from "lucide-react";
import { effectName, effectsOf } from "../../domain/effects";
import type { Clip } from "../../domain/types";
import styles from "./ClipFxBadge.module.css";

const MOVES = [
  ["position", "Position"],
  ["scale", "Scale"],
  ["rotation", "Rotation"],
  ["opacity", "Opacity"],
] as const;

/**
 * What a timeline clip has on it (17B): a mark for its switched-on effects and one for what is animated, at the end of
 * its name's row, each with the names in its tooltip. Bypassed-only stacks show nothing, since the picture is unchanged.
 * Memoised on the clip object, so playback ticks never re-render it.
 */
export const ClipFxBadge = memo(function ClipFxBadge({ clip }: { clip: Clip }) {
  const effects = [...new Set(effectsOf(clip).filter((e) => !e.bypass).map(effectName))];
  const moves = MOVES.filter(([p]) => clip.keyframes?.some((k) => k.property === p && k.keys.length)).map(([, name]) => name);
  if (!effects.length && !moves.length) return null;
  return (
    <span className={styles.marks}>
      {moves.length > 0 && (
        <span className={styles.mark} title={`${moves.join(", ")} animated. Open the track's keyframes to see them.`}>
          <span className={styles.key} aria-hidden />
          <span className="visually-hidden">{moves.join(", ")}</span>
        </span>
      )}
      {effects.length > 0 && (
        <span className={styles.mark} title={`${effects.join(", ")}. Select the clip to edit them in Properties.`}>
          <Sparkles size={11} aria-hidden />
          <span className="visually-hidden">{effects.join(", ")}</span>
        </span>
      )}
    </span>
  );
});
