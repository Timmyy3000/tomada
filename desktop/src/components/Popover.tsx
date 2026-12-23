import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import styles from "./Popover.module.css";

/**
 * A popover attached to the control that opens it. Escape or an outside click
 * closes it and returns focus to the trigger. It renders at the body with fixed positioning,
 * opens on its preferred side, flips to the other side when that has more room, and shifts to
 * stay inside the window. A dialog that opens closes it, unless the popover belongs to that dialog.
 */
export function Popover({
  open,
  onClose,
  trigger,
  children,
  placement = "above",
  align = "start",
  offset = 0,
  gap = GAP,
  passive = false,
  label,
}: {
  open: boolean;
  onClose: () => void;
  trigger: ReactNode;
  children: ReactNode;
  placement?: "above" | "below";
  align?: "start" | "end";
  /** Moved along from where `align` puts it, in px to the right: a menu of a row of buttons that hangs from the row. */
  offset?: number;
  /** From the button, in px, where it isn't the usual 5. */
  gap?: number | undefined;
  /** It opened by being pointed at, while the keyboard is elsewhere: Escape closes it and still goes where it was meant. */
  passive?: boolean;
  label: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = popRef.current;
    if (!open || !el) return;
    const place = () => {
      const anchor = ref.current!.getBoundingClientRect();
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const w = el.offsetWidth;
      const h = el.offsetHeight;
      const below = anchor.bottom + gap;
      const above = anchor.top - gap - h;
      const roomBelow = vh - anchor.bottom;
      const roomAbove = anchor.top;
      const flip = placement === "below" ? below + h > vh - EDGE && roomAbove > roomBelow : above < EDGE && roomBelow > roomAbove;
      const top = (placement === "below") !== flip ? below : above;
      const left = (align === "end" ? anchor.right - w : anchor.left) + offset;
      el.style.left = `${left + shift(left, left + w, vw)}px`;
      el.style.top = `${top + shift(top, top + h, vh)}px`;
      // Its motion begins at the trigger.
      el.style.transformOrigin = `${(anchor.left + anchor.right) / 2 - parseFloat(el.style.left)}px ${top === below ? 0 : h}px`;
      if (flip) el.dataset.flipped = "";
      else delete el.dataset.flipped;
    };
    place();
    // Fixed to the window: follow the trigger when anything scrolls or the window resizes.
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    // Its content can grow while it is open (a list that loads): keep it off its trigger and inside the window.
    const grown = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    grown?.observe(el);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      grown?.disconnect();
    };
  }, [open, placement, align, offset, gap]);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (ref.current && !ref.current.contains(target) && !popRef.current?.contains(target)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (passive) return onClose();
        e.stopPropagation();
        onClose();
        ref.current?.querySelector<HTMLElement>("[data-popover-trigger]")?.focus();
      }
    };
    const onDialog = (e: Event) => {
      if (!(e.target as Node).contains(ref.current)) onClose();
    };
    document.addEventListener(DIALOG_OPENED, onDialog);
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener(DIALOG_OPENED, onDialog);
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open, onClose, passive]);
  return (
    <div className={styles.anchor} ref={ref}>
      {trigger}
      {/* In a portal with fixed positioning, so no scrolling or clipping container can cut it off. */}
      {open &&
        createPortal(
          <div ref={popRef} role="dialog" aria-label={label} className={styles.popover} data-placement={placement}>
            {children}
          </div>,
          document.body,
        )}
    </div>
  );
}

/** What a DialogFrame sends from its box when it opens. */
export const DIALOG_OPENED = "tomada:dialog-opened";

/** Distance kept from the window edges. */
const EDGE = 8;
/** Space between the trigger and the popover (--space-4). */
const GAP = 5;

/** How far to move a span [start, end] so it fits inside [EDGE, size - EDGE]; the start wins when it cannot fit. */
function shift(start: number, end: number, size: number): number {
  if (start < EDGE) return EDGE - start;
  if (end > size - EDGE) return Math.max(EDGE - start, size - EDGE - end);
  return 0;
}
