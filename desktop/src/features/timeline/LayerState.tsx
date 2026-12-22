import { memo } from "react";
import { Eye, EyeOff, Lock } from "lucide-react";
import { IconButton } from "../../components/Button";
import { stateOf, type Layer } from "../../domain/layers";
import type { Id } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { PlacedMenu, type MenuPlace } from "./PlacedMenu";
import styles from "./Timeline.module.css";

type Key = "hidden" | "locked";

/** The eye and lock of some layers: what they are now, what a press does, and why it can't. A mix turns on first. */
export function useLayerState(name: string, layers: readonly Layer[], group?: { label: string; layers: readonly Layer[] }) {
  const api = useEditorApi();
  const blocked = useEditor((s) => s.unsupported("layerState"));
  const one = (key: Key) => {
    const now = stateOf(layers, key);
    const on = now !== true;
    const verb = key === "hidden" ? (on ? "Hide" : "Show") : on ? "Lock" : "Unlock";
    const done = key === "hidden" ? (on ? "Hid" : "Showed") : on ? "Locked" : "Unlocked";
    const through = !on && group && stateOf(group.layers, key) === true;
    return {
      now,
      verb,
      label: `${verb} ${name}`,
      title: blocked ?? (through ? `${key === "hidden" ? "Hidden" : "Locked"} with ${group.label}. ${verb} only ${name}` : on && key === "locked" ? `Lock ${name} so edits skip it` : `${verb} ${name}`),
      toggle: () => {
        if (!blocked) void api.getState().edit({ type: "layerState", ids: layers.map((l): Id => l.id), patch: { [key]: on } }, `${done} ${name}`, `${verb} ${name}`);
      },
    };
  };
  return { blocked, hidden: one("hidden"), locked: one("locked") };
}

/** The two buttons, side by side as Properties has them. */
export const LayerSwitches = memo(function LayerSwitches({ name, layers, group, className }: { name: string; layers: readonly Layer[]; group?: { label: string; layers: readonly Layer[] } | undefined; className?: string | undefined }) {
  const { blocked, hidden, locked } = useLayerState(name, layers, group);
  return (
    <>
      <IconButton label={hidden.label} title={hidden.title} aria-pressed={hidden.now} aria-disabled={!!blocked || undefined} muted className={className} data-slot="state" onClick={hidden.toggle}>
        {hidden.now === true ? <EyeOff size={16} /> : <Eye size={16} />}
      </IconButton>
      <IconButton label={locked.label} title={locked.title} aria-pressed={locked.now} aria-disabled={!!blocked || undefined} muted className={className} data-slot="lock" onClick={locked.toggle}>
        <Lock size={15} strokeWidth={locked.now === true ? 2.75 : 2} />
      </IconButton>
    </>
  );
});

/** A row's one switch: its lock while it is locked, else its eye. The other is in the row's menu. */
export const HeadSwitch = memo(function HeadSwitch({ name, layers, group }: { name: string; layers: readonly Layer[]; group?: { label: string; layers: readonly Layer[] } | undefined }) {
  const { blocked, hidden, locked } = useLayerState(name, layers, group);
  const by = locked.now === true ? locked : hidden;
  return (
    <button type="button" className={styles.state} data-slot="state" aria-label={by.label} title={by.title} aria-pressed={by.now} aria-disabled={!!blocked || undefined} onClick={by.toggle}>
      {locked.now === true ? <Lock size={15} aria-hidden /> : hidden.now === true ? <EyeOff size={15} aria-hidden /> : <Eye size={15} aria-hidden />}
    </button>
  );
});

/** What opens a group, or all groups of a row. */
export interface GroupToggle {
  open: boolean;
  toggle: () => void;
}

/** The menu of a bar or a row: open its group, hide it, lock it. */
export function LayerMenu({ name, layers, group, at, anchor, back, onClose }: { name: string; layers: readonly Layer[]; group?: GroupToggle | undefined; at: MenuPlace; anchor?: HTMLElement | null; /** The bar or button it belongs to: focus goes back there. */ back: HTMLElement; onClose: () => void }) {
  const state = useLayerState(name, layers);
  const run = (f: () => void) => () => {
    onClose();
    back.focus();
    f();
  };
  return (
    <PlacedMenu label={name} at={at} anchor={anchor ?? null} width={236} onClose={onClose}>
      <MenuHeading>{name}</MenuHeading>
      {group && (
        <>
          <MenuItem keys={group.open ? "Left" : "Right"} onClick={run(group.toggle)}>
            {group.open ? "Close group" : "Open group"}
          </MenuItem>
          <MenuSeparator />
        </>
      )}
      <MenuItem reason={state.blocked} onClick={run(state.hidden.toggle)}>
        {state.hidden.verb}
      </MenuItem>
      <MenuItem reason={state.blocked} onClick={run(state.locked.toggle)}>
        {state.locked.verb}
      </MenuItem>
    </PlacedMenu>
  );
}
