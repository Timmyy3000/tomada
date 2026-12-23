import { useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { still } from "./motion";
import styles from "./Tabs.module.css";

/**
 * A few choices side by side, one of them on: the pages of a panel or dialog, or with `choice` a value (radio
 * buttons). Arrow keys (up and down too for a value), Home and End move and choose; Tab goes on to what follows. With `id`, a tab is
 * `<id>-tab-<value>` and names its panel `<id>-panel-<value>`, which the caller gives its role and id.
 */
export function Tabs<T extends string>({
  label,
  value,
  options,
  onChange,
  choice = false,
  disabled,
  id,
  className,
}: {
  label: string;
  value: T;
  options: { value: T; label: ReactNode }[];
  onChange: (value: T) => void;
  choice?: boolean;
  disabled?: boolean | undefined;
  id?: string;
  className?: string | undefined;
}) {
  const box = useRef<HTMLDivElement>(null);
  /** Where the chosen one stood. */
  const from = useRef<{ value: T; left: number; width: number } | null>(null);
  useLayoutEffect(() => {
    const at = box.current?.querySelector<HTMLElement>('[aria-selected="true"], [aria-checked="true"]');
    if (!at) return;
    const was = from.current;
    const now = { value, left: at.offsetLeft, width: at.offsetWidth };
    from.current = now;
    if (!was || was.value === value || !now.width || still()) return;
    at.animate?.([{ transform: `translateX(${was.left + was.width / 2 - now.left - now.width / 2}px) scaleX(${was.width / now.width})` }, { transform: "none" }], { duration: 140, easing: "cubic-bezier(0.77, 0, 0.175, 1)", pseudoElement: "::before" });
  }, [value]);
  const onKeyDown = (e: KeyboardEvent) => {
    const n = options.length;
    const i = options.findIndex((o) => o.value === value);
    const key = choice ? e.key.replace("Down", "Right").replace("Up", "Left") : e.key;
    const to = key === "ArrowRight" ? i + 1 : key === "ArrowLeft" ? i - 1 + n : key === "Home" ? 0 : key === "End" ? n - 1 : null;
    if (to === null || disabled) return;
    e.preventDefault();
    onChange(options[to % n]!.value);
    box.current?.querySelectorAll<HTMLElement>("button")[to % n]?.focus();
  };
  return (
    <div ref={box} role={choice ? "radiogroup" : "tablist"} aria-label={label} className={[styles.tabs, className].filter(Boolean).join(" ")} onKeyDown={onKeyDown}>
      {options.map((o) => {
        const on = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            role={choice ? "radio" : "tab"}
            {...(choice ? { "aria-checked": on } : { "aria-selected": on })}
            {...(id && !choice ? { id: `${id}-tab-${o.value}`, "aria-controls": `${id}-panel-${o.value}` } : {})}
            tabIndex={on ? 0 : -1}
            disabled={disabled}
            className={styles.tab}
            onClick={() => !on && onChange(o.value)}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}
