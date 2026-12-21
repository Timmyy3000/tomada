import { useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import type { EditOp } from "../../domain/edits";
import { framedSize, framingOf, keyframesOf, valueAt } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Easing, KeyProp, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./PropertiesPanel.module.css";

/*
 * Transform with keyframes (17F). Each property has a diamond: it adds a key at the playhead, or removes the one
 * there. Position is one diamond for X and Y together. A selected key opens a card under its row with the clip's
 * keys, previous and next, Remove and the key's incoming easing. Properties and the timeline lanes share the
 * selected key (store.selectedKey). Every change is one undoable edit.
 */

const EASINGS: { id: Easing; name: string }[] = [
  { id: "linear", name: "Linear" },
  { id: "easeIn", name: "Ease in" },
  { id: "easeOut", name: "Ease out" },
  { id: "smooth", name: "Smooth" },
];

/** A row's keyed properties: Position keys X and Y together. */
export interface Animated {
  props: KeyProp[];
  /** As it reads in labels: "Scale", "Position", "Blur radius". */
  label: string;
}

const minus = (n: number) => String(n).replace("-", "\u2212");

export function TransformSection({ project, clip, name, locked }: { project: Project; clip: Clip; name: string; locked: boolean }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const blocked = api.getState().unsupported("value") ?? (locked ? `${name} is on a locked track.` : null);
  const now = (prop: KeyProp) => Math.round(valueAt(clip, prop, frame));
  const set = (prop: KeyProp, value: number, label: string, unit: string) =>
    void api.getState().edit({ type: "value", clipIds: [clip.id], prop, value, frame }, `Set ${label} on ${name} to ${minus(value)}${unit}`, `Set ${label} on ${name}`);
  const asset = project.media.find((m) => m.id === clip.assetId);
  const box = framedSize(project.sequence.frame, asset, framingOf(clip));
  const scale = now("scale");

  const field = (prop: KeyProp, label: string, unit: "px" | "%" | "°") => (
    <NumberField
      label={`${label} in ${{ px: "pixels", "%": "percent", "°": "degrees" }[unit]}`}
      value={now(prop)}
      unit={unit}
      disabled={!!blocked}
      onCommit={(v) => set(prop, v, label, unit === "px" ? " px" : unit)}
    />
  );
  const row = (a: Animated, children: React.ReactNode) => (
    <>
      <div className={styles.effectRow}>
        <span>{a.label}</span>
        <span className={styles.fields}>{children}</span>
        <Diamond clip={clip} animated={a} disabled={blocked} />
      </div>
      <KeyCard clip={clip} animated={a} fps={project.sequence.fps} disabled={blocked} />
    </>
  );

  return (
    <section className={styles.section} aria-labelledby="props-transform">
      <div className={styles.sectionHead}>
        <h3 id="props-transform" className={styles.sectionTitle}>
          Transform
        </h3>
        <Button
          variant="quiet"
          compact
          disabled={!!blocked}
          aria-label={`Reset Transform on ${name}`}
          onClick={() => void api.getState().edit({ type: "reset", clipIds: [clip.id], section: "transform" }, `Reset Transform on ${name}`, `Reset Transform on ${name}`)}
        >
          Reset
        </Button>
      </div>
      {row(
        { props: ["x", "y"], label: "Position" },
        <>
          <span className={styles.unitField}>X{field("x", "Position X", "px")}</span>
          <span className={styles.unitField}>Y{field("y", "Position Y", "px")}</span>
        </>,
      )}
      {row(
        { props: ["scale"], label: "Scale" },
        <>
          <span className={styles.unitField}>{field("scale", "Scale", "%")}</span>
          <span className={styles.derived} data-testid="scale-pixels">
            {Math.round((box.width * scale) / 100)} × {Math.round((box.height * scale) / 100)} px
          </span>
        </>,
      )}
      {row({ props: ["rotation"], label: "Rotation" }, <span className={styles.unitField}>{field("rotation", "Rotation", "°")}</span>)}
      {row(
        { props: ["opacity"], label: "Opacity" },
        <>
          <OpacitySlider value={now("opacity")} disabled={!!blocked} onCommit={(v) => set("opacity", v, "Opacity", "%")} />
          <span className={styles.unitField}>{field("opacity", "Opacity", "%")}</span>
        </>,
      )}
      {blocked && <p className={styles.hint}>{blocked}</p>}
    </section>
  );
}

/** A number typed and saved on Enter or leaving the field; blank or not a number puts the old value back. */
export function NumberField({ label, value, unit, disabled, onCommit }: { label: string; value: number; unit: string; disabled: boolean; onCommit: (v: number) => void }) {
  const [text, setText] = useState<string | null>(null);
  return (
    <>
      <input
        type="text"
        inputMode="numeric"
        aria-label={label}
        value={text ?? minus(value)}
        disabled={disabled}
        style={{ width: `${Math.max(3, minus(value).length)}ch` }}
        onChange={(e) => setText(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") setText(null);
        }}
        onBlur={() => {
          const v = text === null || !text.trim() ? NaN : Number(text.replace("\u2212", "-"));
          setText(null);
          if (Number.isFinite(v) && Math.round(v) !== value) onCommit(Math.round(v));
        }}
      />
      {unit}
    </>
  );
}

/** Opacity's slider: saved once, on release. */
function OpacitySlider({ value, disabled, onCommit }: { value: number; disabled: boolean; onCommit: (v: number) => void }) {
  const [draft, setDraft] = useState<number | null>(null);
  const end = () => {
    if (draft === null) return;
    setDraft(null);
    if (draft !== value) onCommit(draft);
  };
  return (
    <input
      type="range"
      className={styles.slider}
      aria-label="Opacity"
      min={0}
      max={100}
      value={draft ?? value}
      disabled={disabled}
      aria-valuetext={`${draft ?? value}%`}
      onChange={(e) => setDraft(Number(e.currentTarget.value))}
      onPointerUp={end}
      onKeyUp={end}
      onBlur={end}
    />
  );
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
  const keys = keyframesOf(clip, animated.props[0]!);
  const here = keys.some((k) => k.at === at);
  const when = formatCompact(frame, fps);
  const { label } = animated;
  const press = async () => {
    const ops: EditOp[] = here
      ? animated.props.map((prop) => ({
          type: "keyframe",
          clipId: clip.id,
          prop,
          at,
          remove: true,
        }))
      : animated.props.map((prop) => ({
          type: "keyframe",
          clipId: clip.id,
          prop,
          at,
          set: { value: valueAt(clip, prop, frame), easing: "linear" },
        }));
    const op: EditOp = ops.length === 1 ? ops[0]! : { type: "batch", ops };
    const done = here
      ? await api.getState().edit(op, `Removed the ${label} keyframe at ${when}`, `Remove ${label} keyframe`)
      : await api.getState().edit(op, `Added a ${label} keyframe at ${when}`, `Add ${label} keyframe`);
    api.getState().selectKey(done && !here ? { clipId: clip.id, prop: animated.props[0]!, at } : null);
  };
  return (
    <IconButton
      label={here ? `Remove the ${label} keyframe at ${when}` : `Add a ${label} keyframe at ${when}`}
      title={disabled ?? (inClip ? undefined : "Move the playhead onto the clip to add a keyframe.")}
      className={styles.diamond}
      data-state={here ? "on" : keys.length ? "animated" : undefined}
      disabled={!!disabled || !inClip}
      onClick={() => void press()}
    >
      <span aria-hidden className={styles.diamondShape} />
    </IconButton>
  );
}

/** The selected key's card under its row (60334): the clip's keys, previous / next, Remove and incoming easing. */
export function KeyCard({ clip, animated, fps, disabled }: { clip: Clip; animated: Animated; fps: number; disabled: string | null }) {
  const api = useEditorApi();
  const selected = useEditor((s) => s.selectedKey);
  const frame = useEditor((s) => s.frame);
  if (!selected || selected.clipId !== clip.id || !animated.props.includes(selected.prop)) return null;
  const keys = keyframesOf(clip, animated.props[0]!);
  const i = keys.findIndex((k) => k.at === selected.at);
  const key = keys[i];
  if (!key) return null;
  const { label, props } = animated;
  const when = keyTime(clip, key.at, fps);
  const pos = (at: number) => `${(at / Math.max(1, clip.duration - 1)) * 100}%`;
  const go = (at: number) => {
    api.getState().selectKey({ clipId: clip.id, prop: props[0]!, at });
    api.getState().seek(clip.start + at);
  };
  const edit = (op: EditOp, text: string, undo: string) => void api.getState().edit(op, text, undo);
  const batch = (ops: EditOp[]): EditOp => (ops.length === 1 ? ops[0]! : { type: "batch", ops });
  const playhead = frame - clip.start;
  return (
    <div className={styles.keyCard} role="group" aria-label={`${label} keyframe at ${when}`}>
      <div className={styles.keyStrip}>
        {playhead >= 0 && playhead < clip.duration && <span className={styles.keyPlayhead} style={{ left: pos(playhead) }} aria-hidden />}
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
              batch(
                props.map((prop) => ({
                  type: "keyframe",
                  clipId: clip.id,
                  prop,
                  at: key.at,
                  remove: true,
                })),
              ),
              `Removed the ${label} keyframe at ${when}`,
              `Remove ${label} keyframe`,
            );
          }}
        >
          Remove
        </Button>
      </div>
      <span className={styles.hint} id={`ease-${clip.id}-${props[0]}`}>
        Incoming easing
      </span>
      <div className={styles.segments} role="radiogroup" aria-labelledby={`ease-${clip.id}-${props[0]}`}>
        {EASINGS.map((e) => (
          <button
            key={e.id}
            type="button"
            role="radio"
            aria-checked={key.easing === e.id}
            className={styles.segment}
            disabled={!!disabled}
            onClick={() =>
              key.easing !== e.id &&
              edit(
                batch(
                  props.map((prop) => ({
                    type: "keyframe",
                    clipId: clip.id,
                    prop,
                    at: key.at,
                    set: {
                      value: keyframesOf(clip, prop).find((k) => k.at === key.at)?.value ?? key.value,
                      easing: e.id,
                    },
                  })),
                ),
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
