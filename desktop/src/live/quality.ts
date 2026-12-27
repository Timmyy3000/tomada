import { useSyncExternalStore } from "react";

/*
 * How large the live preview is drawn while the film plays and while somebody scrubs. Kept on this computer and not in
 * the project: nothing that is exported, and no still an agent asks for, changes by it. At rest the picture is sharp.
 */

export const QUALITIES = ["full", "half", "quarter"] as const;
export type Drawn = (typeof QUALITIES)[number];
export type Quality = "auto" | Drawn;

/** The part of the viewer's width and height. */
export const PART: Record<Drawn, number> = { full: 1, half: 0.5, quarter: 0.25 };

const KEY = "tomada.previewQuality";
const listeners = new Set<() => void>();
let chosen: Quality | null = null;
/** What the preview is drawn at now. */
let used: Drawn = "full";
const tell = () => listeners.forEach((l) => l());

const read = (): Quality => {
  try {
    const kept = localStorage.getItem(KEY);
    return QUALITIES.find((q) => q === kept) ?? "auto";
  } catch {
    return "auto";
  }
};

export const previewQuality = (): Quality => (chosen ??= read());

/** Counts at once, also while the film plays. */
export function setPreviewQuality(now: Quality): void {
  chosen = now;
  try {
    localStorage.setItem(KEY, now);
  } catch {
    // No storage: for this run only.
  }
  tell();
}

/** The live engine says what it draws at. */
export function setUsedQuality(now: Drawn): void {
  if (used === now) return;
  used = now;
  tell();
}

export function onQuality(changed: () => void): () => void {
  listeners.add(changed);
  return () => void listeners.delete(changed);
}

export const usePreviewQuality = (): Quality => useSyncExternalStore(onQuality, previewQuality);
export const useUsedQuality = (): Drawn => useSyncExternalStore(onQuality, () => used);

/** For tests: read it again, as a new start would. */
export function reloadPreviewQuality(): void {
  [chosen, used] = [null, "full"];
}

/** So much is looked at together (ms). */
const WINDOW_MS = 1000;
/** After a start, a jump or another size the first pictures are waited for: that is no falling behind (ms). */
const BEGINS_MS = 800;
/** Of the pictures due so many come in time where it keeps up, and where nobody could say that it does. */
const KEEPS_UP = 0.95;
const BEHIND = 0.85;
/** How long it has to keep up before a larger picture is tried, at first and at most (ms). Each try that fails doubles it. */
const TRY_MS = 10_000;
const MOST_TRY_MS = 320_000;

/**
 * Auto: down a step when the preview falls behind, up again when there is room. Whether there is can only be tried, so
 * where a try failed the next one waits twice as long: a film that is too much for full is not seen to change all the time.
 */
export class Pace {
  private step = 0;
  private from = 0;
  private due = 0;
  private shown = 0;
  /** Windows in a row in which it was behind. */
  private late = 0;
  /** Since when it keeps up, by time spent playing. */
  private good = 0;
  private patience = TRY_MS;
  /** A larger picture is being tried. */
  private trying = false;

  get quality(): Drawn {
    return QUALITIES[this.step]!;
  }

  /** Playing starts, here or elsewhere, or goes on at another size. */
  begins(now: number) {
    this.from = now + BEGINS_MS;
    this.due = this.shown = this.late = 0;
  }

  /** The clock has come to another frame at `now`, and there was a new picture for it or not. True when the size changes. */
  saw(now: number, picture: boolean): boolean {
    if (now < this.from) return false;
    this.due++;
    if (picture) this.shown++;
    if (now - this.from < WINDOW_MS) return false;
    const kept = this.shown / this.due;
    const took = now - this.from;
    [this.from, this.due, this.shown] = [now, 0, 0];
    this.late = kept < BEHIND ? this.late + 1 : 0;
    this.good = kept >= KEEPS_UP ? this.good + took : 0;
    // Two in a row: one alone may be a single hitch, as at a cut.
    if (this.late > 1) return this.go(1, now);
    if (this.good < this.patience) return false;
    // It has kept up for as long as before a try: the last one held, and the next need not wait longer.
    if (this.trying) [this.trying, this.patience] = [false, TRY_MS];
    return this.go(-1, now);
  }

  private go(by: 1 | -1, now: number): boolean {
    const step = Math.min(Math.max(this.step + by, 0), QUALITIES.length - 1);
    this.good = this.late = 0;
    if (step === this.step) return false;
    if (by > 0 && this.trying) this.patience = Math.min(this.patience * 2, MOST_TRY_MS);
    this.trying = by < 0;
    this.step = step;
    this.begins(now);
    return true;
  }
}
