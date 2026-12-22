import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Eye, EyeOff, Lock } from "lucide-react";
import { IconButton } from "../../components/Button";
import { groupName, stateOf, targetsOf, within, type LayerBar } from "../../domain/layers";
import { useEditor, useEditorApi } from "../../state/store";
import { focusMenu, onMenuKeyDown } from "../agent/shared";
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

/** The two buttons, as a track's header has them. */
export const LayerSwitches = memo(function LayerSwitches({ name, bars, group, className }: { name: string; bars: readonly LayerBar[]; group?: LayerBar | undefined; className?: string | undefined }) {
  const { hidden, locked } = useLayerState(name, bars, group);
  return (
    <>
      <IconButton label={hidden.label} title={hidden.title} aria-pressed={hidden.now} aria-disabled={!!hidden.why || undefined} muted className={className} data-slot="state" onClick={hidden.toggle}>
        {hidden.now === true ? <EyeOff size={16} /> : <Eye size={16} />}
      </IconButton>
      <IconButton label={locked.label} title={locked.title} aria-pressed={locked.now} aria-disabled={!!locked.why || undefined} muted className={className} data-slot="lock" onClick={locked.toggle}>
        <Lock size={15} strokeWidth={locked.now === true ? 2.75 : 2} />
      </IconButton>
    </>
  );
});

/** A bar's right-click menu: hide or lock just that group, word or drawing, where its row holds others too. */
export function LayerMenu({ bar, at, onClose }: { bar: LayerBar; at: { x: number; y: number }; onClose: () => void }) {
  const name = bar.label;
  const state = useLayerState(name, [bar]);
  const why = state.hidden.why ?? state.locked.why;
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: at.x, top: at.y });
  useLayoutEffect(() => {
    const { offsetWidth: w, offsetHeight: h } = ref.current!;
    setPos({ left: Math.max(8, Math.min(at.x, window.innerWidth - w - 8)), top: Math.max(8, Math.min(at.y, window.innerHeight - h - 8)) });
  }, [at.x, at.y]);
  useEffect(() => {
    const from = document.activeElement as HTMLElement | null;
    focusMenu(ref.current);
    const onDown = (e: PointerEvent) => !ref.current?.contains(e.target as Node) && onClose();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      onClose();
      from?.focus();
    };
    document.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [onClose]);
  return createPortal(
    <div ref={ref} role="menu" aria-label={name} className={styles.trackMenu} style={pos} onKeyDown={onMenuKeyDown} onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.preventDefault()}>
      <div className={`${styles.menuHeading} ${styles.menuName}`}>{name}</div>
      {(["hidden", "locked"] as const).map((key) => {
        const Icon = key === "locked" ? Lock : state.hidden.now === true ? EyeOff : Eye;
        return (
          <button
            key={key}
            type="button"
            role="menuitem"
            className={styles.roleRow}
            aria-disabled={!!state[key].why || undefined}
            aria-describedby={state[key].why ? "layer-menu-why" : undefined}
            onClick={() => {
              if (state[key].why) return;
              state[key].toggle();
              onClose();
            }}
          >
            <Icon size={16} aria-hidden />
            <span className={styles.flex}>{state[key].verb}</span>
          </button>
        );
      })}
      {why && (
        <p id="layer-menu-why" className={styles.menuWhy}>
          {why}
        </p>
      )}
    </div>,
    document.body,
  );
}
