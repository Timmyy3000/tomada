import type { Clip, Effect, Id } from "./types";

/**
 * Group 17 filter catalogue. Only Blur is worked out; the other tiles are names from the approved
 * frames and stay disabled ("Coming soon"). No look is invented for them.
 */
export const FILTERS = [
  { id: "blur", name: "Blur", ready: true },
  { id: "warm", name: "Warm", ready: false },
  { id: "fade", name: "Fade", ready: false },
  { id: "cool", name: "Cool", ready: false },
  { id: "softLight", name: "Soft light", ready: false },
  { id: "plum", name: "Plum", ready: false },
] as const;

/** 17A shows 12 px. */
export const DEFAULT_BLUR_RADIUS = 12;
// ponytail: no approved blur range yet (Group17.txt §4); 0–100 px until the engine contract sets one.
export const BLUR_RANGE = { min: 0, max: 100 };

export const effectsOf = (c: Clip): Effect[] => c.effects ?? [];

/** The total blur radius the clip shows, in frame pixels: bypassed effects don't count. */
export const blurOf = (effects: Effect[]): number => effects.reduce((sum, e) => (e.kind === "blur" && !e.bypass ? sum + e.radius : sum), 0);

/** A new effect id unique within the clip's stack. */
export function newEffectId(c: Clip): Id {
  const taken = new Set(effectsOf(c).map((e) => e.id));
  let i = 1;
  while (taken.has(`fx${i}`)) i++;
  return `fx${i}`;
}

export const clampRadius = (v: number) => Math.round(Math.min(BLUR_RANGE.max, Math.max(BLUR_RANGE.min, v)));

/** `effects` with the one whose id matches replaced by `f` of it (dropped when `f` returns null). */
export function updateEffect(effects: Effect[], id: Id, f: (e: Effect) => Effect | null): Effect[] {
  return effects.flatMap((e) => (e.id === id ? (f(e) ?? []) : [e]));
}
