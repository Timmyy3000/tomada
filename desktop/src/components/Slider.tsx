import { useState, type CSSProperties, type InputHTMLAttributes } from "react";
import styles from "./Slider.module.css";

/**
 * A value along a line. `onDrag` hears every step, and null when it is let go; `onCommit` hears the value once, on
 * release, when it has changed. What only follows the hand (zoom, volume) needs just `onDrag`.
 */
export function Slider({
  label,
  value,
  min = 0,
  max = 100,
  limit = max,
  valueText,
  onDrag,
  onCommit,
  className,
  ...rest
}: Omit<InputHTMLAttributes<HTMLInputElement>, "value" | "min" | "max" | "type" | "onChange" | "onDrag" | "aria-label"> & {
  label: string;
  value: number;
  min?: number;
  max?: number;
  /** How far it can go now, when that is short of `max`. */
  limit?: number;
  /** As it is said aloud: "80%". */
  valueText?: string;
  onDrag?: (value: number | null) => void;
  onCommit?: (value: number) => void;
}) {
  const [draft, setDraft] = useState<number | null>(null);
  const shown = onCommit ? (draft ?? value) : value;
  const end = () => {
    if (draft === null) return;
    setDraft(null);
    onDrag?.(null);
    if (draft !== value) onCommit?.(draft);
  };
  return (
    <input
      {...rest}
      type="range"
      aria-label={label}
      aria-valuetext={valueText}
      className={[styles.slider, className].filter(Boolean).join(" ")}
      style={{ ...rest.style, "--at": (shown - min) / (max - min || 1) } as CSSProperties}
      min={min}
      max={max}
      value={shown}
      onChange={(e) => {
        const v = Math.min(limit, Number(e.currentTarget.value));
        if (onCommit) setDraft(v);
        onDrag?.(v);
      }}
      onPointerUp={end}
      onKeyUp={end}
      onBlur={end}
    />
  );
}
