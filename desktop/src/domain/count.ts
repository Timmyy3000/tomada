import type { Frames } from "./types";

/*
 * A number that counts, in a text (docs/changing-text.md of the engine). The engine keeps the text with a place for the
 * number in it; a person sees the words before and after it, and the number it ends at.
 */

/** Between thousands. With a point, decimals take a comma. */
export type Separator = "none" | "comma" | "point" | "space";

export interface Count {
  before: string;
  after: string;
  from: number;
  to: number;
  /** From the first of its keys to the last; 0 for one that stands still. */
  takes: Frames;
  /** 0 to 6. */
  decimals: number;
  separator: Separator;
}

/** Where the number stands in the engine's text. */
const PLACE = "{number}";
export const MOST = 1e12;

const SIGN: Record<Separator, string> = { none: "", comma: ",", point: ".", space: "\u00a0" };

/** The number as the engine writes it. */
export function written(value: number, { decimals, separator }: Pick<Count, "decimals" | "separator">): string {
  const [whole, part] = Math.abs(value).toFixed(decimals).split(".") as [string, string?];
  const digits = whole.replace(/\B(?=(\d{3})+$)/g, SIGN[separator]) + (part ? `${separator === "point" ? "," : "."}${part}` : "");
  // Nothing is not less than nothing.
  return value < 0 && /[1-9]/.test(digits) ? `-${digits}` : digits;
}

/**
 * A number as a person types it, or null: "10,000", "10 000" and "10000" are ten thousand, "49.99" and "49,99" are not.
 * A point before three digits parts thousands only where the number is written that way.
 */
export function readNumber(text: string, separator: Separator): number | null {
  const typed = text.trim().replace("\u2212", "-").replace(/[\s\u00a0]/g, "");
  if (!/^-?[\d.,]*\d[\d.,]*$/.test(typed)) return null;
  const last = Math.max(typed.lastIndexOf(","), typed.lastIndexOf("."));
  const sign = typed[last];
  const grouped = sign !== undefined && /^-?\d{1,3}([.,]\d{3})+$/.test(typed) && typed.split(sign).length === typed.split(/[.,]/).length;
  const thousands = grouped && (sign === "," ? separator !== "point" || typed.split(",").length > 2 : separator === "point" || typed.split(".").length > 2);
  const plain = last < 0 || thousands ? typed.replace(/[.,]/g, "") : `${typed.slice(0, last).replace(/[.,]/g, "")}.${typed.slice(last + 1)}`;
  const value = Number(plain);
  return Number.isFinite(value) ? value : null;
}

/** The text as it reads once it has counted. */
export const atRest = (c: Count) => `${c.before}${written(c.to, c)}${c.after}`;

/** The engine's text, and back. What is typed can't hold a second place for the number. */
export const textOf = (c: Pick<Count, "before" | "after">) => `${c.before.replaceAll(PLACE, "")}${PLACE}${c.after.replaceAll(PLACE, "")}`;
export function around(text: string): Pick<Count, "before" | "after"> {
  const at = text.indexOf(PLACE);
  return at < 0 ? { before: text, after: "" } : { before: text.slice(0, at), after: text.slice(at + PLACE.length) };
}
