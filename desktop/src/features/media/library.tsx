import type { HTMLAttributes, ReactNode } from "react";
import { createPortal } from "react-dom";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import styles from "./library.module.css";

/** A library panel's own buttons: beside its name in the panel's header, or in a row of their own where there is none. */
export function HeadActions({ children }: { children: ReactNode }) {
  const slot = useHeaderSlots((s) => s.slots.media);
  return slot ? createPortal(children, slot) : <div className={styles.head}>{children}</div>;
}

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
        {title && <p className={styles.footTitle}>{title}</p>}
        {children}
      </div>
      {actions && <div className={styles.footActions}>{actions}</div>}
    </div>
  );
}
