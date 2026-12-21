import { useState } from "react";
import { Eye, EyeOff, Plus, Trash2 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { BLUR_RANGE, clampRadius, DEFAULT_BLUR_RADIUS, effectsOf, updateEffect } from "../../domain/effects";
import type { Clip, Effect } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import styles from "./PropertiesPanel.module.css";

/**
 * A clip's filters in Properties (17B), in the order they apply. Each change is one undoable edit; a radius
 * drag shows in the viewer as it moves and is saved once, when it ends.
 */
export function EffectsSection({ clip, name, locked }: { clip: Clip; name: string; locked: boolean }) {
  const api = useEditorApi();
  const effects = effectsOf(clip);
  const blocked = api.getState().unsupported("effects") ?? (locked ? `${name} is on a locked track.` : null);
  const commit = (next: Effect[], label: string, undoLabel: string) => void api.getState().edit({ type: "effects", clipId: clip.id, effects: next }, label, undoLabel);

  return (
    <section className={styles.section} aria-labelledby="props-effects">
      <div className={styles.sectionHead}>
        <h3 id="props-effects" className={styles.sectionTitle}>
          Effects
        </h3>
        <IconButton label="Add an effect" onClick={() => api.getState().setRailTool("effects")}>
          <Plus size={16} />
        </IconButton>
      </div>
      {effects.length === 0 && <p className={styles.hint}>No effects. Add one with +, or from the wand in the tool rail.</p>}
      {effects.map((e) => (
        <BlurRows
          key={e.id}
          effect={e}
          disabled={blocked}
          onChange={(f, label, undoLabel) => commit(updateEffect(effects, e.id, f), label, undoLabel)}
          onDrag={(radius) =>
            api.getState().setEffectPreview(radius === null ? null : { clipId: clip.id, effects: updateEffect(effects, e.id, (x) => ({ ...x, radius })) })
          }
          name={name}
        />
      ))}
    </section>
  );
}

function BlurRows({
  effect,
  disabled,
  name,
  onChange,
  onDrag,
}: {
  effect: Effect;
  disabled: string | null;
  name: string;
  onChange: (f: (e: Effect) => Effect | null, label: string, undoLabel: string) => void;
  onDrag: (radius: number | null) => void;
}) {
  // While a drag or a typed value is in progress; saved on release, Enter or leaving the field.
  const [draft, setDraft] = useState<number | null>(null);
  const [text, setText] = useState<string | null>(null);
  const radius = draft ?? effect.radius;
  const setRadius = (v: number) => {
    const r = clampRadius(v);
    if (r !== effect.radius) onChange((e) => ({ ...e, radius: r }), `Set Blur on ${name} to ${r} px`, `Set Blur radius on ${name}`);
  };
  const endDrag = () => {
    if (draft === null) return;
    setDraft(null);
    onDrag(null);
    setRadius(draft);
  };
  const off = !!effect.bypass;

  return (
    <div className={styles.effect} data-bypassed={off || undefined}>
      <div className={styles.effectHead}>
        <IconButton
          label={off ? `Turn Blur on for ${name}` : `Turn Blur off for ${name}`}
          disabled={!!disabled}
          onClick={() => onChange((e) => (off ? withoutBypass(e) : { ...e, bypass: true }), off ? `Turned Blur on for ${name}` : `Turned Blur off for ${name}`, off ? `Turn Blur on for ${name}` : `Turn Blur off for ${name}`)}
        >
          {off ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
        <span className={styles.effectName}>Blur</span>
        <Button
          variant="quiet"
          compact
          disabled={!!disabled || effect.radius === DEFAULT_BLUR_RADIUS}
          onClick={() => onChange((e) => ({ ...e, radius: DEFAULT_BLUR_RADIUS }), `Reset Blur on ${name}`, `Reset Blur on ${name}`)}
        >
          Reset
        </Button>
        <IconButton label={`Remove Blur from ${name}`} disabled={!!disabled} onClick={() => onChange(() => null, `Removed Blur from ${name}`, `Remove Blur from ${name}`)}>
          <Trash2 size={16} />
        </IconButton>
      </div>
      <label className={styles.effectRow}>
        <span>Radius</span>
        <input
          type="range"
          className={styles.slider}
          min={BLUR_RANGE.min}
          max={BLUR_RANGE.max}
          step={1}
          value={radius}
          disabled={!!disabled}
          aria-valuetext={`${radius} px`}
          onChange={(e) => {
            const v = Number(e.currentTarget.value);
            setDraft(v);
            onDrag(v);
          }}
          onPointerUp={endDrag}
          onKeyUp={endDrag}
          onBlur={endDrag}
        />
        <span className={styles.unitField}>
          <input
            type="text"
            inputMode="numeric"
            aria-label="Blur radius in pixels"
            value={text ?? String(radius)}
            disabled={!!disabled}
            onChange={(e) => setText(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              if (e.key === "Escape") setText(null);
            }}
            onBlur={() => {
              const v = text === null ? NaN : Number(text.replace("\u2212", "-"));
              setText(null);
              if (Number.isFinite(v)) setRadius(v);
            }}
          />
          px
        </span>
      </label>
      {disabled && <p className={styles.hint}>{disabled}</p>}
    </div>
  );
}

function withoutBypass(e: Effect): Effect {
  const { bypass: _b, ...rest } = e;
  return rest;
}
