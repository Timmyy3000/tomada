import { useState } from "react";
import { ChevronLeft, ChevronRight, Minus, Plus } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import type { EditOp } from "../../domain/edits";
import { framedSize, framingOf, keyframesOf, positionAt, sameTarget, targetKey, valueAt, type NumberTarget } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Ease, KeyTarget, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./PropertiesPanel.module.css";
import { FieldWhy, isTheirs, useDraft, type Began } from "./useDraft";

/*
 * Transform with keyframes (17F). Each property has a diamond: it adds a key at the playhead, or removes the one
 * there. Position is one diamond for X and Y together. A selected key opens a card under its row with the clip's
 * keys, previous and next, Remove and the key's incoming easing. Properties and the timeline lanes share the
 * selected key (store.selectedKey). Every change is one undoable edit.
 */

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

const POSITION = { property: "position" } as const;
const SCALE = { property: "scale" } as const;
const ROTATION = { property: "rotation" } as const;
const OPACITY = { property: "opacity" } as const;

const minus = (n: number) => String(n).replace("-", "\u2212");

export function TransformSection({ project, clip, name, locked }: { project: Project; clip: Clip; name: string; locked: boolean }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const blocked = api.getState().unsupported("value") ?? (locked ? `${name} is on a locked track.` : null);
  type Field = NumberTarget | "x" | "y";
  const position = positionAt(clip, frame);
  const now = (f: Field) => said(typeof f === "string" ? position[f] : valueAt(clip, f, frame));
  const set = (f: Field, value: number, label: string, unit: string, at: { frame: number; project?: string | undefined } = { frame }) =>
    api
      .getState()
      .tryEdit(
        { type: "value", clipIds: [clip.id], ...(typeof f === "string" ? { target: POSITION, axis: f } : { target: f }), value, frame: at.frame },
        `Set ${label} on ${name} to ${minus(value)}${unit}`,
        `Set ${label} on ${name}`,
        at.project,
      );
  const asset = project.media.find((m) => m.id === clip.assetId);
  const box = framedSize(project.sequence.frame, asset, framingOf(clip));
  const scale = now(SCALE);

  const field = (f: Field, label: string, unit: "px" | "%" | "°") => (
    <NumberField
      label={`${label} in ${{ px: "pixels", "%": "percent", "°": "degrees" }[unit]}`}
      value={now(f)}
      unit={unit}
      disabled={!!blocked}
      onCommit={(v, began) => set(f, v, label, unit === "px" ? " px" : unit, began)}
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
        { target: POSITION, label: "Position" },
        <>
          <span className={styles.unitField}>X{field("x", "Position X", "px")}</span>
          <span className={styles.unitField}>Y{field("y", "Position Y", "px")}</span>
        </>,
      )}
      {row(
        { target: SCALE, label: "Scale" },
        <>
          <span className={styles.unitField}>{field(SCALE, "Scale", "%")}</span>
          <span className={styles.derived} data-testid="scale-pixels">
            {Math.round((box.width * scale) / 100)} × {Math.round((box.height * scale) / 100)} px
          </span>
        </>,
      )}
      {row({ target: ROTATION, label: "Rotation" }, <span className={styles.unitField}>{field(ROTATION, "Rotation", "°")}</span>)}
      {row(
        { target: OPACITY, label: "Opacity" },
        <>
          <OpacitySlider value={now(OPACITY)} disabled={!!blocked} onCommit={(v) => void set(OPACITY, v, "Opacity", "%").then((why) => why && api.getState().notify(why))} />
          <span className={styles.unitField}>{field(OPACITY, "Opacity", "%")}</span>
        </>,
      )}
      {blocked && <p className={styles.hint}>{blocked}</p>}
    </section>
  );
}

/** What a number field says of a value: to one decimal, or with those that matter for a small one. */
export const said = (v: number) => (Math.abs(v) >= 1 ? Math.round(v * 10) / 10 : Number(v.toPrecision(2)));

/** A number typed and saved on Enter or leaving the field (useDraft.tsx); left blank, the old value is back. */
export function NumberField({ label, value, unit, disabled, least = -Infinity, most = Infinity, onCommit }: { label: string; value: number; unit: string; disabled: boolean; least?: number; most?: number; onCommit: (v: number, began: Began<number>) => Promise<string | null> }) {
  const draft = useDraft<number, number>(value, (text, shown) => {
    if (!text.trim()) return null;
    const v = Number(text.trim().replace("\u2212", "-").replace(",", ".").replace(/\s*(px|%|°)$/, ""));
    if (!Number.isFinite(v)) return { why: "Type a number." };
    const to = said(Math.min(most, Math.max(least, v)));
    return to === shown ? null : { value: to };
  }, onCommit);
  const text = draft.text ?? minus(value);
  return (
    <>
      <input
        type="text"
        inputMode="numeric"
        aria-label={label}
        aria-invalid={draft.why ? true : undefined}
        value={text}
        disabled={disabled}
        style={{ width: `${Math.max(3, text.length)}ch` }}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
          if (e.key === "Escape" && isTheirs(e)) draft.drop();
        }}
        onBlur={draft.commit}
      />
      {unit}
      <FieldWhy why={draft.why} />
    </>
  );
}

/** Opacity's slider: saved once, on release. */
export function OpacitySlider({ value, disabled, onCommit }: { value: number; disabled: boolean; onCommit: (v: number) => void }) {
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

/** A time with − and + for one frame. */
export function Stepper({ label, value, disabled, onStep }: { label: string; value: string; disabled: boolean; onStep: (delta: number) => void }) {
  return (
    <span className={styles.stepper}>
      <IconButton className={styles.step} label={`${label} −1 frame`} disabled={disabled} onClick={() => onStep(-1)}>
        <Minus size={14} />
      </IconButton>
      <span className={styles.tc}>{value}</span>
      <IconButton className={styles.step} label={`${label} +1 frame`} disabled={disabled} onClick={() => onStep(1)}>
        <Plus size={14} />
      </IconButton>
    </span>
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
