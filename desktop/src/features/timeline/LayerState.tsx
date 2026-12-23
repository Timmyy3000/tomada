import { memo } from "react";
import { Eye, EyeOff, Lock } from "lucide-react";
import { groupName, stateOf, targetsOf, within, type LayerBar } from "../../domain/layers";
import { useEditor, useEditorApi } from "../../state/store";
import { MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { PlacedMenu, type MenuPlace } from "./PlacedMenu";
import styles from "./Timeline.module.css";

type Key = "hidden" | "locked";

/** The eye and lock of some layers: what they are now, what a press does, and why it can't. A mix turns on first. */
export function useLayerState(name: string, bars: readonly LayerBar[], group?: LayerBar) {
  const api = useEditorApi();
  const blocked = useEditor((s) => s.unsupported("layerState"));
  const layers = bars.flatMap((b) => b.layers);
  const one = (key: Key) => {
    const now = stateOf(layers, key);
    const on = now !== true;
    const verb = key === "hidden" ? (on ? "Hide" : "Show") : on ? "Lock" : "Unlock";
    const done = key === "hidden" ? (on ? "Hid" : "Showed") : on ? "Locked" : "Unlocked";
    // With a group of the project around it, it is that group's to show again.
    const by = on ? undefined : bars.map((b) => b.layers.map((l) => l.held?.[key]?.by).find((path) => path !== undefined && !(b.group !== undefined && within(path, b.group)))).find((path) => path !== undefined);
    const state = key === "hidden" ? "Hidden" : "Locked";
    const stays = by === undefined ? null : `${state} with ${groupName(by)}. ${verb} ${groupName(by)} to ${verb.toLowerCase()} it.`;
    const why = blocked ?? stays;
    const through = !on && group && stateOf(group.layers, key) === true;
    return {
      now,
      verb,
      label: `${verb} ${name}`,
      why,
      title: why ?? (through ? `${state} with ${group.label}. ${verb} only ${name}` : on && key === "locked" ? `Lock ${name} so edits skip it` : `${verb} ${name}`),
      toggle: () => {
        const { ids, groups } = targetsOf(bars);
        if (!why) void api.getState().edit({ type: "layerState", ids: [...ids], ...(groups?.length ? { groups: [...groups] } : {}), patch: { [key]: on } }, `${done} ${name}`, `${verb} ${name}`);
      },
    };
  };
  return { hidden: one("hidden"), locked: one("locked") };
}

/** A row's one switch: its lock while it is locked, else its eye. The other is in the row's menu. */
export const HeadSwitch = memo(function HeadSwitch({ name, bars, group }: { name: string; bars: readonly LayerBar[]; group?: LayerBar | undefined }) {
  const { hidden, locked } = useLayerState(name, bars, group);
  const by = locked.now === true ? locked : hidden;
  return (
    <button type="button" className={styles.state} data-slot="state" aria-label={by.label} title={by.title} aria-pressed={by.now} aria-disabled={!!by.why || undefined} onClick={by.toggle}>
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
export function LayerMenu({ name, bars, group, at, anchor, back, onClose }: { name: string; bars: readonly LayerBar[]; group?: GroupToggle | undefined; at: MenuPlace; anchor?: HTMLElement | null; /** The bar or button it belongs to: focus goes back there. */ back: HTMLElement; onClose: () => void }) {
  const state = useLayerState(name, bars);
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
      <MenuItem reason={state.hidden.why} onClick={run(state.hidden.toggle)}>
        {state.hidden.verb}
      </MenuItem>
      <MenuItem reason={state.locked.why} onClick={run(state.locked.toggle)}>
        {state.locked.verb}
      </MenuItem>
    </PlacedMenu>
  );
}
