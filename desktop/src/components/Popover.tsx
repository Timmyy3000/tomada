import { useEffect, useRef, type ReactNode } from "react";
import styles from "./Popover.module.css";

/**
 * A popover attached to the control that opens it. Escape or an outside click
 * closes it and returns focus to the trigger.
 */
export function Popover({
  open,
  onClose,
  trigger,
  children,
  placement = "above",
  align = "start",
  label,
}: {
  open: boolean;
  onClose: () => void;
  trigger: ReactNode;
  children: ReactNode;
  placement?: "above" | "below";
  align?: "start" | "end";
  label: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
        ref.current?.querySelector<HTMLElement>("[data-popover-trigger]")?.focus();
      }
    };
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open, onClose]);
  return (
    <div className={styles.anchor} ref={ref}>
      {trigger}
      {open && (
        <div role="dialog" aria-label={label} className={[styles.popover, styles[placement], align === "end" && styles.alignEnd].filter(Boolean).join(" ")}>
          {children}
        </div>
      )}
    </div>
  );
}
