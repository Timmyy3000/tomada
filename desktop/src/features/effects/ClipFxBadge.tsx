import { memo } from "react";
import { effectName, effectsOf } from "../../domain/effects";
import type { Clip, KeyTrack } from "../../domain/types";
import styles from "./ClipFxBadge.module.css";

const MOVES = [
  ["position", "Position"],
  ["scale", "Scale"],
  ["rotation", "Rotation"],
  ["opacity", "Opacity"],
] as const;

/** What is animated by these keys, by name. */
export const movesOf = (keys: readonly KeyTrack[] | undefined): string => MOVES.filter(([p]) => keys?.some((k) => k.property === p && k.keys.length)).map(([, name]) => name).join(", ");

/** What is animated, on a clip's bar or a group's. */
export const MovesBadge = ({ moves, title }: { moves: string; title: string }) => (
  <span className={`${styles.badge} ${styles.named}`} title={title}>
    <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden>
      <path d="M4 0 8 4 4 8 0 4Z" fill="currentColor" />
    </svg>
    <span>{moves}</span>
  </span>
);

/**
 * What a timeline clip has on it (17B, and layers on the timeline): its switched-on effects and what is animated, by
 * name where the clip has the `room`, else "fx" for the effects alone. Bypassed-only stacks show nothing, since the
 * picture is unchanged. ClipView mounts it after the clip name. Memoised on the clip object, so playback ticks never
 * re-render it.
 */
export const ClipFxBadge = memo(function ClipFxBadge({ clip, room = false }: { clip: Clip; room?: boolean }) {
  const effects = [...new Set(effectsOf(clip).filter((e) => !e.bypass).map(effectName))];
  const moves = room && movesOf(clip.keyframes);
  return (
    <>
      {moves && <MovesBadge moves={moves} title="Animated. Open the track's keyframes to see them." />}
      {effects.length > 0 && (
        <span className={`${styles.badge} ${room ? styles.named : ""}`} title={`${effects.join(", ")}. Select the clip to edit them in Properties.`}>
          {room ? <span>{effects.join(", ")}</span> : "fx"}
        </span>
      )}
    </>
  );
});
