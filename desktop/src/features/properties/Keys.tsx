import { ChevronLeft, ChevronRight, Trash2 } from "lucide-react";
import { IconButton } from "../../components/Button";
import { KeyDiamond } from "../../components/KeyDiamond";
import { eased } from "../../domain/easing";
import type { EditOp } from "../../domain/edits";
import { keyframesOf, positionAt, sameTarget, valueAt } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Ease, KeyTarget } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./parts.module.css";
import { seconds, Seconds } from "./parts";

const EASES: { id: Extract<Ease, string>; name: string }[] = [
  { id: "linear", name: "Linear" },
  { id: "smooth", name: "Smooth" },
  { id: "ease_out", name: "Ease out" },
  { id: "ease_in", name: "Ease in" },
];
/** Stays at the key before until this one. The engine learnt it later than the others. */
const HOLD: (typeof EASES)[number] = { id: "hold", name: "Hold" };

/** One that only the agent sets, by its name: Back, Spring, or Custom for a curve of its own. */
const easeName = (ease: Ease) => {
  if (typeof ease !== "string") return "Custom";
  const words = ease.replace(/_/g, " ");
  return words[0]!.toUpperCase() + words.slice(1);
};
/** The two that jump, as steps: a line through their points would lean. */
const STEPS: Partial<Record<Extract<Ease, string>, string>> = { hold: "M3 23H31V7", jump: "M3 23V7H31" };
const curve = (ease: Ease) => (typeof ease === "string" && STEPS[ease]) || `M${Array.from({ length: 41 }, (_, i) => `${(3 + (28 * i) / 40).toFixed(1)} ${(23 - 16 * eased(ease, i / 40)).toFixed(1)}`).join("L")}`;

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
    const op: EditOp = here ? { type: "keyframe", clipId: clip.id, target, at, remove: true } : { type: "keyframe", clipId: clip.id, target, at, set: { value } };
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

/** The selected key, under its row: the clip's keys, previous and next, when it is, Remove, and how the value comes to it. */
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
  const eases = api.getState().unsupported("heldKeys") === null ? [...EASES, HOLD] : EASES;
  const agents = !eases.some((e) => e.id === key.ease);
  return (
    <div className={styles.keys} role="group" aria-label={`${label} keyframe at ${when}`}>
      <div className={styles.lane}>
        <div className={styles.strip}>
          {/* From the first key to the last; in accent the way to the selected one, which the easing below shapes. */}
          <span className={styles.keySpan} style={{ left: pos(keys[0]!.at), width: `calc(${pos(keys.at(-1)!.at)} - ${pos(keys[0]!.at)})` }} aria-hidden />
          {i > 0 && <span className={styles.keyFill} style={{ left: pos(keys[i - 1]!.at), width: `calc(${pos(key.at)} - ${pos(keys[i - 1]!.at)})` }} aria-hidden />}
          {playhead >= lo && playhead <= hi && <span className={styles.keyPlayhead} style={{ left: pos(playhead) }} aria-hidden />}
          {keys.map((k, j) => (
            <button
              key={k.at}
              type="button"
              className={styles.keyDot}
              style={{ left: pos(k.at) }}
              data-selected={j === i || undefined}
              aria-label={`${label} keyframe at ${keyTime(clip, k.at, fps)}`}
              title={seconds(k.at, fps)}
              aria-current={j === i || undefined}
              onClick={() => go(k.at)}
            />
          ))}
        </div>
      </div>
      <div className={styles.keyNav}>
        <IconButton label="Previous keyframe" disabled={i === 0} onClick={() => go(keys[i - 1]!.at)}>
          <ChevronLeft size={16} />
        </IconButton>
        <IconButton label="Next keyframe" disabled={i === keys.length - 1} onClick={() => go(keys[i + 1]!.at)}>
          <ChevronRight size={16} />
        </IconButton>
        <span className={styles.keyCount}>
          Key {i + 1} of {keys.length}
        </span>
        <Seconds frames={key.at} fps={fps} />
        <IconButton
          label="Remove"
          title="Remove this key"
          className={styles.keyRemove}
          disabled={!!disabled}
          onClick={() => {
            api.getState().selectKey(null);
            edit({ type: "keyframe", clipId: clip.id, target, at: key.at, remove: true }, `Removed the ${label} keyframe at ${when}`, `Remove ${label} keyframe`);
          }}
        >
          <Trash2 size={14} />
        </IconButton>
      </div>
      <div className={styles.eases} role="radiogroup" aria-label="Incoming easing">
        {[...eases, ...(agents ? [{ id: key.ease, name: easeName(key.ease) }] : [])].map((e) => (
          <button
            key={e.name}
            type="button"
            role="radio"
            aria-checked={key.ease === e.id}
            className={styles.ease}
            disabled={!!disabled}
            onClick={() =>
              key.ease !== e.id &&
              edit({ type: "keyframe", clipId: clip.id, target, at: key.at, set: { value: key.value, ease: e.id } }, `Set the ${label} keyframe at ${when} to ${e.name}`, `Set ${label} easing`)
            }
          >
            <svg width="34" height="26" viewBox="0 0 34 26" aria-hidden>
              <path d={curve(e.id)} fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            {e.name}
          </button>
        ))}
      </div>
    </div>
  );
}
