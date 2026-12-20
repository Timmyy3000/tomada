import type { ButtonHTMLAttributes, ReactNode } from "react";
import styles from "./Button.module.css";

type Variant = "primary" | "secondary" | "quiet";

export function Button({
  variant = "secondary",
  compact = false,
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; compact?: boolean }) {
  const cls = [styles.button, variant === "primary" && styles.primary, variant === "quiet" && styles.quiet, compact && styles.compact, className]
    .filter(Boolean)
    .join(" ");
  return <button type="button" className={cls} {...rest} />;
}

/** Icon-only control: always has an accessible name and a native tooltip. */
export function IconButton({
  label,
  children,
  muted = false,
  className,
  ...rest
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label"> & { label: string; children: ReactNode; muted?: boolean }) {
  return (
    <button type="button" aria-label={label} title={label} className={[styles.icon, muted && styles.muted, className].filter(Boolean).join(" ")} {...rest}>
      {children}
    </button>
  );
}
