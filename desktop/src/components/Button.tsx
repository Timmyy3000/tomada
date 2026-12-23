import type { ButtonHTMLAttributes, ReactNode } from "react";
import styles from "./Button.module.css";

type Variant = "primary" | "secondary" | "quiet" | "danger";

/** Primary (white) is for the one main action of a screen or dialog. `compact` changes nothing any more: drop it. */
export function Button({
  variant = "secondary",
  compact: _,
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; compact?: boolean }) {
  const cls = [styles.button, variant !== "secondary" && styles[variant], className].filter(Boolean).join(" ");
  return <button type="button" className={cls} {...rest} />;
}

/** Icon-only control: always has an accessible name and a native tooltip. `muted` changes nothing any more: drop it. */
export function IconButton({
  label,
  children,
  muted: _,
  className,
  ...rest
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label"> & { label: string; children: ReactNode; muted?: boolean }) {
  return (
    <button type="button" aria-label={label} title={label} className={[styles.icon, className].filter(Boolean).join(" ")} {...rest}>
      {children}
    </button>
  );
}
