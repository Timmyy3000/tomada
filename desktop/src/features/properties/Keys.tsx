import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { KeyDiamond } from "../../components/KeyDiamond";
import type { EditOp } from "../../domain/edits";
import { keyframesOf, positionAt, sameTarget, targetKey, valueAt } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Ease, KeyTarget } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./PropertiesPanel.module.css";

const EASES: { id: Extract<Ease, string>; name: string }[] = [
  { id: "linear", name: "Linear" },
  { id: "ease_in", name: "Ease in" },
  { id: "ease_out", name: "Ease out" },
  { id: "smooth", name: "Smooth" },
];

/** A row's keyed property, in the contract's tagged form (Position is one property, X and Y together). */
export interface Animated {
  target: KeyTarget;
  /** As it reads in labels: "Scale", "Position", "Blur radius". */
  label: string;
}

/** Seconds of a key on the project clock, as Properties and the lanes say it. */
const keyTime = (clip: Clip, at: number, fps: number) => formatCompact(clip.start + at, fps);

/**
 * A property's keyframe diamond. Filled: a key at the playhead (press to remove it). Outlined in accent: animated,
 * no key here (press to add one with the value showing now). Plain: not animated (press to start).
 */
export function Diamond({ clip, animated, disabled }: { clip: Clip; animated: Animated; disabled: string | null }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const fps = useEditor((s) => s.project?.sequence.fps ?? 30);
  const at = frame - clip.start;
  const inClip = at >= 0 && at < clip.duration;
  const { label, target } = animated;
  const keys = keyframesOf(clip, target);
  const here = keys.some((k) => k.at === at);
  const when = formatCompact(frame, fps);
  const press = async () => {
    const value = target.property === "position" ? positionAt(clip, frame) : valueAt(clip, target, frame);
    const op: EditOp = here ? { type: "keyframe", clipId: clip.id, target, at, remove: true } : { type: "keyframe", clipId: clip.id, target, at, set: { value, ease: "linear" } };
    const done = here
      ? await api.getState().edit(op, `Removed the ${label} keyframe at ${when}`, `Remove ${label} keyframe`)
      : await api.getState().edit(op, `Added a ${label} keyframe at ${when}`, `Add ${label} keyframe`);
    api.getState().selectKey(done && !here ? { clipId: clip.id, target, at } : null);
  };
  return (
    <KeyDiamond
      label={here ? `Remove the ${label} keyframe at ${when}` : `Add a ${label} keyframe at ${when}`}
      title={disabled ?? (inClip ? undefined : "Move the playhead onto the clip to add a keyframe.")}
      state={here ? "on" : keys.length ? "animated" : undefined}
      disabled={!!disabled || !inClip}
      onClick={() => void press()}
    />
  );
}

/** The selected key's card under its row (60334): the clip's keys, previous / next, Remove and incoming easing. */
export function KeyCard({ clip, animated, fps, disabled }: { clip: Clip; animated: Animated; fps: number; disabled: string | null }) {
  const api = useEditorApi();
  const selected = useEditor((s) => s.selectedKey);
  const frame = useEditor((s) => s.frame);
  const { label, target } = animated;
  if (!selected || selected.clipId !== clip.id || !sameTarget(selected.target, target)) return null;
  const keys = keyframesOf(clip, target);
  const i = keys.findIndex((k) => k.at === selected.at);
  const key = keys[i];
  if (!key) return null;
  const when = keyTime(clip, key.at, fps);
  // The strip spans the clip, and reaches out to a key kept outside it (after a trim) so that one shows too.
  const lo = Math.min(0, keys[0]!.at);
  const hi = Math.max(clip.duration - 1, keys.at(-1)!.at);
  const pos = (at: number) => `${((at - lo) / Math.max(1, hi - lo)) * 100}%`;
  const go = (at: number) => {
    api.getState().selectKey({ clipId: clip.id, target, at });
    api.getState().seek(clip.start + at);
  };
  const edit = (op: EditOp, text: string, undo: string) => void api.getState().edit(op, text, undo);
  const playhead = frame - clip.start;
  return (
    <div className={styles.keyCard} role="group" aria-label={`${label} keyframe at ${when}`}>
      <div className={styles.keyStrip}>
        {/* Filled from the first key to the selected one, the playhead's flag above (60334). */}
        <span className={styles.keyFill} style={{ left: pos(keys[0]!.at), width: `calc(${pos(key.at)} - ${pos(keys[0]!.at)})` }} aria-hidden />
        {playhead >= lo && playhead <= hi && <span className={styles.keyPlayhead} style={{ left: pos(playhead) }} aria-hidden />}
        {keys.map((k, j) => (
          <button
            key={k.at}
            type="button"
            className={styles.keyDot}
            style={{ left: pos(k.at) }}
            data-selected={j === i || undefined}
            aria-label={`${label} keyframe at ${keyTime(clip, k.at, fps)}`}
            aria-current={j === i || undefined}
            onClick={() => go(k.at)}
          />
        ))}
        {keys.map((k, j) => (
          <span key={`t${k.at}`} className={styles.keyTime} style={{ left: pos(k.at) }} data-selected={j === i || undefined} aria-hidden>
            {keyTime(clip, k.at, fps)}
          </span>
        ))}
      </div>
      <div className={styles.keyNav}>
        <IconButton label="Previous keyframe" disabled={i === 0} onClick={() => go(keys[i - 1]!.at)}>
          <ChevronLeft size={16} />
        </IconButton>
        <span className={styles.keyCount}>
          Keyframe {i + 1} of {keys.length}
        </span>
        <IconButton label="Next keyframe" disabled={i === keys.length - 1} onClick={() => go(keys[i + 1]!.at)}>
          <ChevronRight size={16} />
        </IconButton>
        <Button
          variant="quiet"
          compact
          className={styles.keyRemove}
          disabled={!!disabled}
          onClick={() => {
            api.getState().selectKey(null);
            edit(
              { type: "keyframe", clipId: clip.id, target, at: key.at, remove: true },
              `Removed the ${label} keyframe at ${when}`,
              `Remove ${label} keyframe`,
            );
          }}
        >
          Remove
        </Button>
      </div>
      <span className={styles.hint} id={`ease-${clip.id}-${targetKey(target)}`}>
        Incoming easing
      </span>
      <div className={styles.segments} role="radiogroup" aria-labelledby={`ease-${clip.id}-${targetKey(target)}`}>
        {EASES.map((e) => (
          <button
            key={e.id}
            type="button"
            role="radio"
            aria-checked={key.ease === e.id}
            className={styles.segment}
            disabled={!!disabled}
            onClick={() =>
              key.ease !== e.id &&
              edit(
                { type: "keyframe", clipId: clip.id, target, at: key.at, set: { value: key.value, ease: e.id } },
                `Set the ${label} keyframe at ${when} to ${e.name}`,
                `Set ${label} easing`,
              )
            }
          >
            {e.name}
          </button>
        ))}
      </div>
    </div>
  );
}
