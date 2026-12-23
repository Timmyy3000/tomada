import type { CSSProperties } from "react";
import { FieldWhy, isTheirs, useDraft, type Began } from "./useDraft";
import styles from "./Field.module.css";

/** With a true minus sign, as numbers are shown. */
export const minus = (n: number) => String(n).replace("-", "\u2212");
/** What a number field says of a value: to one decimal, or with those that matter for a small one. */
export const said = (v: number) => (Math.abs(v) >= 1 ? Math.round(v * 10) / 10 : Number(v.toPrecision(2)));

/**
 * A number typed and saved on Enter or leaving the field (useDraft.tsx); left blank, the old value is back. One outside
 * `least` and `most` is refused and says so, never saved as another. An angle past half a turn is the same angle, so
 * 270 is −90.
 */
export function NumberField({
  label,
  axis,
  value,
  unit,
  disabled,
  least = -Infinity,
  most = Infinity,
  decimals,
  read,
  onCommit,
}: {
  label: string;
  /** The letter in front: "X". */
  axis?: string;
  value: number;
  /** Empty where it goes without saying. */
  unit: string;
  disabled: boolean;
  least?: number;
  most?: number;
  /** How many are kept, where one is too few. */
  decimals?: number;
  /** What is typed, as a number, where it can be written in other ways; null when it is none. */
  read?: (text: string) => number | null;
  /** Says why it couldn't be saved, or null. */
  onCommit: (v: number, began: Began<number>) => Promise<string | null>;
}) {
  const draft = useDraft<number, number>(value, (text, shown) => {
    if (!text.trim()) return null;
    let v = read ? (read(text) ?? NaN) : Number(text.trim().replace("\u2212", "-").replace(",", ".").replace(/\s*(px|%|°|s)$/, ""));
    if (!Number.isFinite(v)) return { why: "Type a number." };
    if (unit === "°" && (v < least || v > most)) v -= 360 * Math.ceil((v - 180) / 360);
    if (v < least || v > most) {
      const name = label.replace(/ in \w+$/, "");
      return { why: most === Infinity ? `${name} starts at ${minus(least)}.` : `${name} goes from ${minus(least)} to ${minus(most)}.` };
    }
    const to = decimals === undefined ? said(v) : Number(v.toFixed(decimals));
    return to === shown ? null : { value: to };
  }, onCommit);
  const text = draft.text ?? minus(value);
  // X and Y have no unit, but keep its place, unless the number needs the room.
  const column = axis && !unit && text.length <= 5;
  return (
    <>
      <label className={`${styles.field} ${styles.number} ${column ? styles.column : ""}`} style={{ "--long": minus(value).length } as CSSProperties}>
        {axis && (
          <span className={styles.unit} aria-hidden>
            {axis}
          </span>
        )}
        <input
          type="text"
          inputMode="numeric"
          aria-label={label}
          aria-invalid={draft.why ? true : undefined}
          value={text}
          disabled={disabled}
          onChange={(e) => draft.type(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
            if (e.key === "Escape" && isTheirs(e)) draft.drop();
          }}
          onBlur={draft.commit}
        />
        {unit && (
          <span className={styles.unit} aria-hidden>
            {unit}
          </span>
        )}
      </label>
      <FieldWhy why={draft.why} />
    </>
  );
}
