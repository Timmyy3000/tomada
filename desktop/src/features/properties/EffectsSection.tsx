import { useCallback, useEffect, useState, type ReactNode } from "react";
import { ChevronRight, Ellipsis, Plus, RotateCcw, Trash2 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { NumberField } from "../../components/NumberField";
import { Popover } from "../../components/Popover";
import { PropertyRow } from "../../components/Section";
import { Slider } from "../../components/Slider";
import { Switch } from "../../components/Switch";
import type { Began } from "../../components/useDraft";
import { applyEffectOp, BLUR_RANGE, clampRadius, DEFAULT_BLUR_RADIUS, effectName, effectsOf, maxRadius } from "../../domain/effects";
import type { EditOp } from "../../domain/edits";
import type { Clip, Effect } from "../../domain/types";
import { keyframesOf, radiusTarget, sameTarget, valueAt } from "../../domain/properties";
import { useEditor, useEditorApi } from "../../state/store";
import { setMediaCollapsed } from "../media/ToolRail";
import { Diamond, KeyCard } from "./Keys";
import { Why } from "./parts";
import styles from "./parts.module.css";

/**
 * A clip's filters in Properties (17B), in the order they apply. Each change is one undoable edit; a radius
 * drag shows in the viewer as it moves and is saved once, when it ends.
 */
export function EffectsSection({ clip, name, locked, picture }: { clip: Clip; name: string; locked: boolean; /** Those there are to add are for pictures. */ picture: boolean }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const fps = useEditor((s) => s.project?.sequence.fps ?? 30);
  const effects = effectsOf(clip);
  const selectedKey = useEditor((s) => s.selectedKey);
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
            picked={selectedKey?.clipId === clip.id && sameTarget(selectedKey.target, target)}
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
      {picture ? <Button
        variant="quiet"
        className={styles.add}
        onClick={() => {
          api.getState().setRailTool("effects");
          setMediaCollapsed(false);
        }}
      >
        <Plus size={15} aria-hidden />
        Add effect
      </Button> : <Why>Ask the chat to add or change effects on sound.</Why>}
    </>
  );
}

/** One effect's line: on or off, its name and what it is set to, a menu, and with `open` what it opens into. */
function EffectHead({
  effect,
  name,
  disabled,
  says,
  open,
  onOpen,
  onBypass,
  onRemove,
  children,
}: {
  effect: Effect;
  name: string;
  disabled: string | null;
  says?: string;
  open?: boolean;
  onOpen?: () => void;
  onBypass: (bypass: boolean, label: string, undoLabel: string) => void;
  onRemove: (label: string, undoLabel: string) => void;
  /** Items of its menu, before Remove. */
  children?: ReactNode;
}) {
  const [menu, setMenu] = useState(false);
  const close = useCallback(() => setMenu(false), []);
  const off = !!effect.bypass;
  const what = effectName(effect);
  const turn = off ? "on" : "off";
  return (
    <div className={styles.effect} data-off={off || undefined}>
      <Switch label={`${what} on ${name}`} checked={!off} disabled={!!disabled} onChange={() => onBypass(!off, `Turned ${what} ${turn} for ${name}`, `Turn ${what} ${turn} for ${name}`)} />
      <span className={styles.effectName} title={what}>
        {what}
      </span>
      <span className={styles.effectSays}>{[says, off && "off"].filter(Boolean).join(", ")}</span>
      <Popover
        open={menu}
        onClose={close}
        placement="below"
        align="end"
        label={`More for ${what} on ${name}`}
        trigger={
          <IconButton label={`More for ${what} on ${name}`} data-popover-trigger aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>
            <Ellipsis size={16} />
          </IconButton>
        }
      >
        <div onClick={(e) => (e.target as Element).closest('[role="menuitem"]:not([aria-disabled])') && close()}>
          <Menu label={what}>
            {children}
            <MenuItem icon={<Trash2 size={16} />} danger reason={disabled} onClick={() => onRemove(`Removed ${what} from ${name}`, `Remove ${what} from ${name}`)}>
              Remove effect
            </MenuItem>
          </Menu>
        </div>
      </Popover>
      {onOpen ? (
        <IconButton label={`Settings of ${what} on ${name}`} className={styles.chevron} aria-expanded={open} onClick={onOpen}>
          <ChevronRight size={14} />
        </IconButton>
      ) : (
        <span className={styles.chevron} />
      )}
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
  picked,
}: {
  /** 17F: the radius's keyframe diamond, and the selected key's card under the row. */
  diamond?: ReactNode;
  card?: ReactNode;
  effect: Effect;
  /** The most this blur may take with the rest of the stack (the 192 cap). */
  max: number;
  disabled: string | null;
  name: string;
  /** The key picked on the timeline is one of this blur. */
  picked: boolean;
  onUpdate: (patch: { radius?: number; bypass?: boolean }, label: string, undoLabel: string) => void;
  onType: (radius: number, began: Began<number>) => Promise<string | null>;
  onRemove: (label: string, undoLabel: string) => void;
  onDrag: (radius: number | null) => void;
}) {
  // While the slider is dragged, which the number follows.
  const [draft, setDraft] = useState<number | null>(null);
  const radius = draft ?? effect.radius;
  // One that is on is what is worked on; one that is off says what it is set to.
  const [open, setOpen] = useState(!effect.bypass);
  useEffect(() => {
    if (picked) setOpen(true);
  }, [picked]);
  return (
    <>
      <EffectHead
        effect={effect}
        name={name}
        disabled={disabled}
        says={`${radius} px`}
        open={open}
        onOpen={() => setOpen(!open)}
        onBypass={(bypass, label, undoLabel) => onUpdate({ bypass }, label, undoLabel)}
        onRemove={onRemove}
      >
        <MenuItem icon={<RotateCcw size={16} />} reason={disabled ?? (effect.radius === DEFAULT_BLUR_RADIUS ? `It is at ${DEFAULT_BLUR_RADIUS} px, where a blur begins.` : null)} onClick={() => onUpdate({ radius: DEFAULT_BLUR_RADIUS }, `Reset Blur on ${name}`, `Reset Blur on ${name}`)}>
          Reset to {DEFAULT_BLUR_RADIUS} px
        </MenuItem>
        <MenuSeparator />
      </EffectHead>
      {open && (
        <>
          <PropertyRow label="Radius" keys={diamond}>
        <Slider
          label="Blur radius"
          min={BLUR_RANGE.min}
          max={BLUR_RANGE.max}
          limit={max}
          value={effect.radius}
          disabled={!!disabled}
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
        <NumberField label="Blur radius in pixels" value={radius} unit="px" disabled={!!disabled} least={BLUR_RANGE.min} most={max} onCommit={(v, began) => onType(clampRadius(v, max), began)} />
      </PropertyRow>
      {card}
        </>
      )}
    </>
  );
}
