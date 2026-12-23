import type { EditOp } from "./edits";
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
/** The contract's radius range. */
export const BLUR_RANGE = { min: 0, max: 100 };

/** An effect's name as people read it: "blur" is Blur, the file "film_look" is Film look. */
export const effectName = (e: Pick<Effect, "effect">): string => {
  const words = e.effect.replace(/_+/g, " ").trim();
  return words ? words[0]!.toUpperCase() + words.slice(1) : "Effect";
};

export const effectsOf = (c: Clip): Effect[] => c.effects ?? [];

/** The contract's caps (0.29): a clip's blurs together, as √(r₁² + r₂² + …) with bypassed ones, and its stack length. */
export const MAX_STACKED_BLUR = 192;
export const MAX_EFFECTS = 32;
export const BLUR_LIMIT = "This clip’s blur is already at its limit.";

const stacked = (effects: Effect[]) => Math.sqrt(effects.reduce((sum, e) => sum + e.radius * e.radius, 0));

/** The blur the clip shows, in frame pixels: blurs in one stack draw as one, σ = √(σ₁² + σ₂²); bypassed ones don't count. */
export const blurOf = (effects: Effect[], radiusOf: (e: Effect) => number = (e) => e.radius): number =>
  stacked(effects.filter((e) => e.effect === "blur" && !e.bypass).map((e) => ({ ...e, radius: radiusOf(e) })));

/** The largest radius effect `id` may take (a new one when absent) with the rest of the stack as it is. */
export const maxRadius = (effects: Effect[], id?: Id): number =>
  Math.min(BLUR_RANGE.max, Math.floor(Math.sqrt(Math.max(0, MAX_STACKED_BLUR ** 2 - stacked(effects.filter((e) => e.id !== id)) ** 2))));

/** Why the engine would refuse this effect op, in words for the user, or null. */
export function effectProblem(effects: Effect[], op: EffectOp): string | null {
  if (op.type === "removeEffect") return effects.some((e) => e.id === op.id) ? null : "That effect isn’t on this clip any more.";
  if (op.type === "addEffect" && effects.length >= MAX_EFFECTS) return `A clip holds at most ${MAX_EFFECTS} effects.`;
  if (op.type === "updateEffect" && !effects.some((e) => e.id === op.id)) return "That effect isn’t on this clip any more.";
  const next = applyEffectOp(effects, op);
  return next !== effects && stacked(next) > MAX_STACKED_BLUR ? BLUR_LIMIT : null;
}

/** A new effect id unique within the clip's stack. */
export function newEffectId(c: Clip): Id {
  const taken = new Set(effectsOf(c).map((e) => e.id));
  let i = 1;
  while (taken.has(`fx${i}`)) i++;
  return `fx${i}`;
}

export const clampRadius = (v: number, max = BLUR_RANGE.max) => Math.round(Math.min(max, Math.max(BLUR_RANGE.min, v)));

type EffectOp = Extract<EditOp, { type: "addEffect" | "updateEffect" | "removeEffect" }>;

/**
 * A stack after one effect op, as the engine applies it: add at `index` (default the end), change only
 * the fields given (bypass false is left out), or remove. An op that names a missing or taken id changes nothing.
 */
export function applyEffectOp(effects: Effect[], op: EffectOp): Effect[] {
  const at = (list: Effect[], e: Effect, index?: number) => {
    const next = [...list];
    next.splice(index ?? next.length, 0, e);
    return next;
  };
  switch (op.type) {
    case "addEffect":
      return effects.some((e) => e.id === op.effect.id) ? effects : at(effects, op.effect, op.index);
    case "removeEffect":
      return effects.filter((e) => e.id !== op.id);
    case "updateEffect": {
      const old = effects.find((e) => e.id === op.id);
      if (!old) return effects;
      const { bypass: _b, ...rest } = old;
      const bypass = op.patch.bypass ?? old.bypass === true;
      const next: Effect = { ...rest, ...(op.patch.radius !== undefined ? { radius: op.patch.radius } : {}), ...(bypass ? { bypass: true } : {}) };
      const others = effects.filter((e) => e.id !== op.id);
      return at(others, next, op.patch.index ?? effects.indexOf(old));
    }
  }
}
