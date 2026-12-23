import { useId, type HTMLAttributes, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import styles from "./Section.module.css";

/**
 * A line that says its name and what it is set to, and opens in place, which its owner keeps, so that only one of several is
 * open. `state` shows while it is closed; `action` (Reset, +) while it is open. Its lines run edge to edge: put it in a panel without side padding.
 */
export function Section({ title, state, action, open, onToggle, children }: { title: string; state?: ReactNode; action?: ReactNode; open: boolean; onToggle: () => void; children: ReactNode }) {
  const id = useId();
  return (
    <section className={styles.section} aria-labelledby={`${id}-title`}>
      <h3 className={styles.head}>
        <button type="button" className={styles.toggle} aria-expanded={open} aria-controls={open ? `${id}-body` : undefined} onClick={onToggle}>
          <span id={`${id}-title`}>{title}</span>{" "}
          <span className={styles.state}>{!open && state}</span>
          <ChevronRight size={14} aria-hidden className={styles.chevron} />
        </button>
      </h3>
      {open && action && <div className={styles.action}>{action}</div>}
      {open && (
        <div id={`${id}-body`} className={styles.body}>
          {children}
        </div>
      )}
    </section>
  );
}

/**
 * A property: its name, its controls at the right, and the place of its keyframe mark, kept free when it has none so
 * that every row lines up. Why a field wasn't saved takes the line below.
 */
export function PropertyRow({ label, wide, keys, children, ...rest }: HTMLAttributes<HTMLDivElement> & { label: ReactNode; /** The label takes the room it needs, where the control is small. */ wide?: boolean; /** A KeyDiamond. */ keys?: ReactNode }) {
  return (
    <div {...rest} className={styles.row} data-wide={wide || undefined}>
      <span className={styles.label}>{label}</span>
      <span className={styles.controls}>{children}</span>
      <span className={styles.keys}>{keys}</span>
    </div>
  );
}
