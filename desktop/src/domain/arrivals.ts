import { textOf, written } from "./count";
import type { Layer } from "./layers";
import type { Frames } from "./types";

/*
 * Words of one text that arrive one by one (docs/changing-text.md of the engine): a time for each word, in the order
 * they are read, from the moment the text appears.
 */

/** The words as they are read; a number that counts is one, at what it ends at. */
export function wordsIn(l: Pick<Layer, "words" | "count">): string[] {
  const { count } = l;
  const split = (text: string) => text.split(/\s+/).filter(Boolean);
  if (!count) return split(l.words ?? "");
  return split(textOf({ before: count.before, after: count.after })).map((w) => w.replace("{number}", written(count.to, count)));
}

/** When each word is there, from the layer's start. Words past the last time come with it. */
export function arrivalsOf(l: Pick<Layer, "words" | "count" | "arrives">): Frames[] | null {
  const times = l.arrives;
  return times?.length ? wordsIn(l).map((_, i) => times[Math.min(i, times.length - 1)]!) : null;
}

/** Evenly one after the other: 0.4 s apart, or closer so that the last is there for a quarter of the time. */
export function spread(words: number, length: Frames, fps: number): Frames[] {
  const step = Math.max(1, Math.round(Math.min(0.4 * fps, (0.75 * length) / Math.max(1, words))));
  return Array.from({ length: words }, (_, i) => Math.min(i * step, Math.max(0, length - 1)));
}

/** Word `i` later by `by`, between the words beside it and while the text is on. */
export function movedWord(at: readonly Frames[], i: number, by: Frames, length: Frames): Frames[] {
  // An agent can have them in another order: then only the text's own time holds it.
  const inOrder = at.every((t, k) => k === 0 || t >= at[k - 1]!);
  const least = inOrder && i > 0 ? at[i - 1]! : 0;
  const most = Math.max(least, Math.min(length - 1, inOrder ? (at[i + 1] ?? Infinity) : Infinity));
  return at.map((t, k) => (k === i ? Math.min(most, Math.max(least, Math.round(t + by))) : t));
}
