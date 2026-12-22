import { useState, type ReactNode } from "react";
import { Plus, RotateCcw, Trash2 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { NumberField } from "../../components/NumberField";
import { PropertyRow } from "../../components/Section";
import { Slider } from "../../components/Slider";
import { Switch } from "../../components/Switch";
import type { Began } from "../../components/useDraft";
import { applyEffectOp, BLUR_RANGE, clampRadius, DEFAULT_BLUR_RADIUS, effectName, effectsOf, maxRadius } from "../../domain/effects";
import type { EditOp } from "../../domain/edits";
import type { Clip, Effect } from "../../domain/types";
import { keyframesOf, radiusTarget, valueAt } from "../../domain/properties";
import { useEditor, useEditorApi } from "../../state/store";
import { setMediaCollapsed } from "../media/ToolRail";
import { Diamond, KeyCard } from "./Keys";
import { Why } from "./parts";
import styles from "./parts.module.css";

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
    <>
      {effects.map((e) => {
        if (e.effect !== "blur") {
          return (
            <EffectHead
              key={e.id}
              effect={e}
              name={name}
              disabled={!!blocked}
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
            disabled={!!blocked}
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
      {!locked && <Why>{blocked}</Why>}
      <Button
        variant="quiet"
        className={styles.add}
        onClick={() => {
          api.getState().setRailTool("effects");
          setMediaCollapsed(false);
        }}
      >
        <Plus size={15} aria-hidden />
        Add effect
      </Button>
    </>
  );
}

/** One effect's line: on or off, its name, and what is done to it. */
function EffectHead({ effect, name, disabled, onBypass, onRemove, children }: { effect: Effect; name: string; disabled: boolean; onBypass: (bypass: boolean, label: string, undoLabel: string) => void; onRemove: (label: string, undoLabel: string) => void; children?: ReactNode }) {
  const off = !!effect.bypass;
  const what = effectName(effect);
  const turn = off ? "on" : "off";
  return (
    <div className={styles.effect} data-off={off || undefined}>
      <Switch label={`${what} on ${name}`} checked={!off} disabled={disabled} onChange={() => onBypass(!off, `Turned ${what} ${turn} for ${name}`, `Turn ${what} ${turn} for ${name}`)} />
      <span className={styles.itemName}>{what}</span>
      {children}
      <IconButton label={`Remove ${what} from ${name}`} disabled={disabled} onClick={() => onRemove(`Removed ${what} from ${name}`, `Remove ${what} from ${name}`)}>
        <Trash2 size={16} />
      </IconButton>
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
  disabled: boolean;
  name: string;
  onUpdate: (patch: { radius?: number; bypass?: boolean }, label: string, undoLabel: string) => void;
  onType: (radius: number, began: Began<number>) => Promise<string | null>;
  onRemove: (label: string, undoLabel: string) => void;
  onDrag: (radius: number | null) => void;
}) {
  // While the slider is dragged, which the number follows.
  const [draft, setDraft] = useState<number | null>(null);
  const radius = draft ?? effect.radius;
  return (
    <>
      <EffectHead effect={effect} name={name} disabled={disabled} onBypass={(bypass, label, undoLabel) => onUpdate({ bypass }, label, undoLabel)} onRemove={onRemove}>
        <IconButton label={`Reset Blur on ${name}`} disabled={disabled || effect.radius === DEFAULT_BLUR_RADIUS} onClick={() => onUpdate({ radius: DEFAULT_BLUR_RADIUS }, `Reset Blur on ${name}`, `Reset Blur on ${name}`)}>
          <RotateCcw size={16} />
        </IconButton>
      </EffectHead>
      <PropertyRow label="Radius" keys={diamond}>
        <Slider
          label="Blur radius"
          min={BLUR_RANGE.min}
          max={BLUR_RANGE.max}
          limit={max}
          value={effect.radius}
          disabled={disabled}
          valueText={`${radius} px`}
          onDrag={(v) => {
            setDraft(v);
            onDrag(v);
          }}
          onCommit={(v) => {
            const r = clampRadius(v, max);
            if (r !== effect.radius) onUpdate({ radius: r }, `Set Blur on ${name} to ${r} px`, `Set Blur radius on ${name}`);
          }}
        />
        <NumberField label="Blur radius in pixels" value={radius} unit="px" disabled={disabled} least={BLUR_RANGE.min} most={max} onCommit={(v, began) => onType(clampRadius(v, max), began)} />
      </PropertyRow>
      {card}
    </>
  );
}
