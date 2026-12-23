import { useId, useRef, type ComponentProps, type ReactNode } from "react";
import { X } from "lucide-react";
import { IconButton } from "./Button";
import styles from "./Field.module.css";

/**
 * A line of text. `icon` in front, `unit` behind it (".mp4"), `why` under it when it can't be used as it is. With
 * `onClear` it is a search: a button empties it, and so does Escape, which goes no further while there is something in it.
 */
export function TextField({
  label,
  icon,
  unit,
  why,
  onClear,
  className,
  onKeyDown,
  ...input
}: Omit<ComponentProps<"input">, "aria-label" | "ref"> & { label: string; icon?: ReactNode; unit?: string; why?: string | undefined; onClear?: () => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const whyId = useId();
  return (
    <>
      <label className={[styles.field, className].filter(Boolean).join(" ")}>
        {icon && (
          <span className={styles.icon} aria-hidden>
            {icon}
          </span>
        )}
        <input
          ref={ref}
          type={onClear ? "search" : "text"}
          aria-label={label}
          aria-invalid={why ? true : undefined}
          aria-describedby={why ? whyId : undefined}
          onKeyDown={(e) => {
            if (onClear && e.key === "Escape" && input.value) {
              e.preventDefault();
              e.stopPropagation();
              onClear();
            } else onKeyDown?.(e);
          }}
          {...input}
        />
        {unit && <span className={styles.unit}>{unit}</span>}
        {onClear && input.value && (
          <IconButton
            label="Clear search"
            className={styles.clear}
            onClick={() => {
              onClear();
              ref.current?.focus();
            }}
          >
            <X size={14} />
          </IconButton>
        )}
      </label>
      {why && (
        <span id={whyId} role="alert" className={`${styles.why} ${styles.start}`}>
          {why}
        </span>
      )}
    </>
  );
}
