import type { HTMLAttributes, ReactNode } from "react";
import styles from "./Notice.module.css";

/** What happened and what to do about it. `warn` is a stop, `danger` a loss. Give it `role="alert"` when it comes by itself. */
export function Notice({ kind, icon, title, actions, children, className, ...rest }: Omit<HTMLAttributes<HTMLDivElement>, "title"> & { kind?: "warn" | "danger"; icon?: ReactNode; title: ReactNode; /** Buttons at the right. */ actions?: ReactNode }) {
  return (
    <div {...rest} className={[styles.notice, className].filter(Boolean).join(" ")} data-kind={kind}>
      {icon && (
        <span className={styles.icon} aria-hidden>
          {icon}
        </span>
      )}
      <div className={styles.text}>
        <p className={styles.title}>{title}</p>
        {children}
      </div>
      {actions && <div className={styles.actions}>{actions}</div>}
    </div>
  );
}
