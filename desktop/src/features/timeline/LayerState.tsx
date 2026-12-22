import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Eye, EyeOff, Lock } from "lucide-react";
import { IconButton } from "../../components/Button";
import { stateOf, type Layer } from "../../domain/layers";
import type { Id } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { focusMenu, onMenuKeyDown } from "../../components/Menu";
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

/** The two buttons, as a track's header has them. */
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

/** A bar's right-click menu: hide or lock just that group, word or drawing, where its row holds others too. */
export function LayerMenu({ name, layers, at, onClose }: { name: string; layers: readonly Layer[]; at: { x: number; y: number }; onClose: () => void }) {
  const state = useLayerState(name, layers);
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
            aria-disabled={!!state.blocked || undefined}
            aria-describedby={state.blocked ? "layer-menu-why" : undefined}
            onClick={() => {
              if (state.blocked) return;
              state[key].toggle();
              onClose();
            }}
          >
            <Icon size={16} aria-hidden />
            <span className={styles.flex}>{state[key].verb}</span>
          </button>
        );
      })}
      {state.blocked && (
        <p id="layer-menu-why" className={styles.menuWhy}>
          {state.blocked}
        </p>
      )}
    </div>,
    document.body,
  );
}
