import { useState, type ReactNode } from "react";
import { Eye, EyeOff, Plus, Trash2 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { applyEffectOp, BLUR_RANGE, clampRadius, DEFAULT_BLUR_RADIUS, effectName, effectsOf, maxRadius } from "../../domain/effects";
import type { EditOp } from "../../domain/edits";
import type { Clip, Effect } from "../../domain/types";
import { keyframesOf, radiusTarget, valueAt } from "../../domain/properties";
import { useEditor, useEditorApi } from "../../state/store";
import { Diamond, KeyCard, NumberField } from "./TransformSection";
import type { Began } from "./useDraft";
import styles from "./PropertiesPanel.module.css";

/**
 * A clip's filters in Properties (17B), in the order they apply. Each change is one undoable edit; a radius
 * drag shows in the viewer as it moves and is saved once, when it ends.
 */
export function EffectsSection({ clip, name, locked }: { clip: Clip; name: string; locked: boolean }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const fps = useEditor((s) => s.project?.sequence.fps ?? 30);
  const effects = effectsOf(clip);
  const blocked = api.getState().unsupported("updateEffect") ?? (locked ? `${name} is on a locked track.` : null);
  const edit = (op: EditOp, label: string, undoLabel: string) => void api.getState().edit(op, label, undoLabel);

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
      {effects.map((e) => {
        if (e.effect !== "blur") {
          return (
            <FileRow
              key={e.id}
              effect={e}
              name={name}
              disabled={blocked}
              onBypass={(bypass, label, undoLabel) => edit({ type: "updateEffect", clipId: clip.id, id: e.id, patch: { bypass } }, label, undoLabel)}
              onRemove={(label, undoLabel) => edit({ type: "removeEffect", clipId: clip.id, id: e.id }, label, undoLabel)}
            />
          );
        }
        // A keyed radius (17F) shows its value at the playhead, and a typed one sets the key there.
        const target = radiusTarget(e.id);
        const keyed = keyframesOf(clip, target).length > 0;
        const animated = { target, label: "Blur radius" };
        return (
          <BlurRows
            key={e.id}
            effect={keyed ? { ...e, radius: Math.round(valueAt(clip, target, frame)) } : e}
            max={maxRadius(effects, e.id)}
            disabled={blocked}
            diamond={<Diamond clip={clip} animated={animated} disabled={blocked} />}
            card={<KeyCard clip={clip} animated={animated} fps={fps} disabled={blocked} />}
            onType={(radius, began) =>
              api
                .getState()
                .tryEdit(
                  keyed ? { type: "value", clipIds: [clip.id], target, value: radius, frame: began.frame } : { type: "updateEffect", clipId: clip.id, id: e.id, patch: { radius } },
                  `Set Blur on ${name} to ${radius} px`,
                  `Set Blur radius on ${name}`,
                  began.project,
                )
            }
            onUpdate={(patch, label, undoLabel) =>
              edit(
                keyed && patch.radius !== undefined && patch.bypass === undefined
                  ? {
                      type: "value",
                      clipIds: [clip.id],
                      target,
                      value: patch.radius,
                      frame,
                    }
                  : { type: "updateEffect", clipId: clip.id, id: e.id, patch },
                label,
                undoLabel,
              )
            }
            onRemove={(label, undoLabel) => edit({ type: "removeEffect", clipId: clip.id, id: e.id }, label, undoLabel)}
            onDrag={(radius) =>
              api.getState().setEffectPreview(
                radius === null
                  ? null
                  : {
                      clipId: clip.id,
                      dragged: e.id,
                      effects: applyEffectOp(effects, {
                        type: "updateEffect",
                        clipId: clip.id,
                        id: e.id,
                        patch: { radius },
                      }),
                    },
              )
            }
            name={name}
          />
        );
      })}
    </section>
  );
}

/** An effect written as a file: on, off or gone. Its values are the agent's to change for now. */
function FileRow({
  effect,
  name,
  disabled,
  onBypass,
  onRemove,
}: {
  effect: Effect;
  name: string;
  disabled: string | null;
  onBypass: (bypass: boolean, label: string, undoLabel: string) => void;
  onRemove: (label: string, undoLabel: string) => void;
}) {
  const off = !!effect.bypass;
  const what = effectName(effect);
  return (
    <div className={styles.effect} data-bypassed={off || undefined}>
      <div className={styles.effectHead}>
        <IconButton
          label={off ? `Turn ${what} on for ${name}` : `Turn ${what} off for ${name}`}
          disabled={!!disabled}
          onClick={() => onBypass(!off, `Turned ${what} ${off ? "on" : "off"} for ${name}`, `Turn ${what} ${off ? "on" : "off"} for ${name}`)}
        >
          {off ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
        <span className={styles.effectName}>{what}</span>
        <IconButton label={`Remove ${what} from ${name}`} disabled={!!disabled} onClick={() => onRemove(`Removed ${what} from ${name}`, `Remove ${what} from ${name}`)}>
          <Trash2 size={16} />
        </IconButton>
      </div>
      <p className={styles.hint}>{disabled ?? "Ask the agent to change its settings."}</p>
    </div>
  );
}

function BlurRows({
  effect,
  disabled,
  name,
  onUpdate,
  onType,
  onRemove,
  onDrag,
  max,
  diamond,
  card,
}: {
  /** 17F: the radius's keyframe diamond, and the selected key's card under the row. */
  diamond?: ReactNode;
  card?: ReactNode;
  effect: Effect;
  /** The most this blur may take with the rest of the stack (the 192 cap). */
  max: number;
  disabled: string | null;
  name: string;
  onUpdate: (patch: { radius?: number; bypass?: boolean }, label: string, undoLabel: string) => void;
  onType: (radius: number, began: Began<number>) => Promise<string | null>;
  onRemove: (label: string, undoLabel: string) => void;
  onDrag: (radius: number | null) => void;
}) {
  // While a drag or a typed value is in progress; saved on release, Enter or leaving the field.
  const [draft, setDraft] = useState<number | null>(null);
  const radius = draft ?? effect.radius;
  const setRadius = (v: number) => {
    const r = clampRadius(v, max);
    if (r !== effect.radius) onUpdate({ radius: r }, `Set Blur on ${name} to ${r} px`, `Set Blur radius on ${name}`);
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
          onClick={() =>
            onUpdate({ bypass: !off }, off ? `Turned Blur on for ${name}` : `Turned Blur off for ${name}`, off ? `Turn Blur on for ${name}` : `Turn Blur off for ${name}`)
          }
        >
          {off ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
        <span className={styles.effectName}>Blur</span>
        <Button
          variant="quiet"
          compact
          disabled={!!disabled || effect.radius === DEFAULT_BLUR_RADIUS}
          aria-label={`Reset Blur on ${name}`}
          onClick={() => onUpdate({ radius: DEFAULT_BLUR_RADIUS }, `Reset Blur on ${name}`, `Reset Blur on ${name}`)}
        >
          Reset
        </Button>
        <IconButton label={`Remove Blur from ${name}`} disabled={!!disabled} onClick={() => onRemove(`Removed Blur from ${name}`, `Remove Blur from ${name}`)}>
          <Trash2 size={16} />
        </IconButton>
      </div>
      <div className={styles.effectRow}>
        <span>Radius</span>
        <input
          type="range"
          aria-label="Blur radius"
          className={styles.slider}
          min={BLUR_RANGE.min}
          max={BLUR_RANGE.max}
          step={1}
          value={radius}
          disabled={!!disabled}
          aria-valuetext={`${radius} px`}
          onChange={(e) => {
            const v = Math.min(max, Number(e.currentTarget.value));
            setDraft(v);
            onDrag(v);
          }}
          onPointerUp={endDrag}
          onKeyUp={endDrag}
          onBlur={endDrag}
        />
        <span className={styles.unitField}>
          <NumberField
            label="Blur radius in pixels"
            value={radius}
            unit="px"
            disabled={!!disabled}
            least={BLUR_RANGE.min}
            most={max}
            onCommit={(v, began) => onType(clampRadius(v, max), began)}
          />
        </span>
        {diamond}
      </div>
      {card}
      {disabled && <p className={styles.hint}>{disabled}</p>}
    </div>
  );
}
