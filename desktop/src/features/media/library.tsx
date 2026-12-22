import type { HTMLAttributes, ReactNode } from "react";
import { createPortal } from "react-dom";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import styles from "./library.module.css";

/** A library panel's own buttons: beside its name in the panel's header, or in a row of their own where there is none. */
export function HeadActions({ children }: { children: ReactNode }) {
  const slot = useHeaderSlots((s) => s.slots.media);
  return slot ? createPortal(<span className={styles.headIcons}>{children}</span>, slot) : <div className={styles.head}>{children}</div>;
}

/** The design's own drawings, where the icon set has moved on to others. */
const drawn = (d: string) =>
  function Drawn({ size = 17 }: { size?: number }) {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <path d={d} vectorEffect="non-scaling-stroke" />
      </svg>
    );
  };
export const ViewIcon = drawn("M3 7h11M18 7h3M3 17h3M10 17h11M14 4.5v5M10 14.5v5");
export const ListIcon = drawn("M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01");
export const GridIcon = drawn("M4 4h6v6H4zM14 4h6v6h-6zM14 14h6v6h-6zM4 14h6v6H4z");

/** What a panel says when it has nothing to list: what this is, what to do, and the buttons for it. */
export function Blank({ title, children, actions, id }: { title: ReactNode; children?: ReactNode; actions?: ReactNode; id?: string }) {
  return (
    <section className={styles.blank} aria-labelledby={id}>
      <h3 id={id} className={styles.title}>
        {title}
      </h3>
      {children}
      {actions && <div className={styles.actions}>{actions}</div>}
    </section>
  );
}

/** The foot of a panel: what is picked, or what is going on, with its buttons beside it, or below a longer text (`tall`). */
export function Foot({ title, actions, tall, children, ...rest }: Omit<HTMLAttributes<HTMLDivElement>, "title" | "className"> & { title?: ReactNode; actions?: ReactNode; tall?: boolean }) {
  return (
    <div {...rest} className={styles.foot} data-tall={tall || undefined}>
      <div className={styles.footText}>
        {title && <p className={styles.footTitle} title={typeof title === "string" ? title : undefined}>{title}</p>}
        {children}
      </div>
      {actions && <div className={styles.footActions}>{actions}</div>}
    </div>
  );
}
