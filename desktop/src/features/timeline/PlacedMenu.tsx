import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { focusMenu, menuSurface, onMenuKeyDown } from "../../components/Menu";
import styles from "./PlacedMenu.module.css";

/** Where a menu opens: its top left corner, and the top of what it belongs to, to open above it where there is no room below. */
export interface MenuPlace {
  x: number;
  y: number;
  above?: number;
}

/** Under a row's head, as the track menus open. */
export const underHead = (el: Element): MenuPlace => {
  const r = (el.closest("[data-head]") ?? el).getBoundingClientRect();
  return { x: r.left + 12, y: r.bottom, above: r.top };
};

/**
 * A menu that opens at a place of the timeline, in a portal so that nothing there covers or clips it. An outside press or
 * Escape closes it, Escape with focus back where it was; `anchor` is the button that closes it itself. Focus begins on
 * what is checked, or on the `first` item. One opened from another lies over it and is closed before it.
 */
export function PlacedMenu({ label, at, anchor, width, first, onClose, onKeyDown, children }: { label: string; at: MenuPlace; anchor?: HTMLElement | null; width: number; first?: boolean; onClose: () => void; onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: at.x, top: at.y });
  // Read before the menu takes the focus, and once: StrictMode runs the effect below twice, the second time from inside.
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  useLayoutEffect(() => {
    const { offsetWidth: w, offsetHeight: h } = ref.current!;
    const room = window.innerHeight - 8;
    const top = at.y + h <= room ? at.y : at.above !== undefined && at.above - h >= 8 ? at.above - h : room - h;
    setPos({ left: Math.max(8, Math.min(at.x, window.innerWidth - w - 8)), top: Math.max(8, top) });
  }, [at.x, at.y, at.above]);
  useEffect(() => {
    const from = anchor ?? opener;
    if (first) ref.current!.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    else focusMenu(ref.current);
    const beside = () => [...document.querySelectorAll('[role="menu"]')].filter((m) => ref.current!.compareDocumentPosition(m) & Node.DOCUMENT_POSITION_FOLLOWING);
    const onDown = (e: PointerEvent) => {
      const to = e.target as Node;
      if (!ref.current?.contains(to) && !anchor?.contains(to) && !beside().some((m) => m.contains(to))) onClose();
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || beside().length) return;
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
  }, [onClose, anchor, first]);
  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label={label}
      className={`${menuSurface} ${styles.menu}`}
      style={{ ...pos, width }}
      onKeyDown={(e) => {
        if (e.key === "Tab") e.preventDefault();
        onKeyDown?.(e);
        if (!e.isPropagationStopped()) onMenuKeyDown(e);
      }}
      onPointerDown={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
    >
      {children}
    </div>,
    document.body,
  );
}
