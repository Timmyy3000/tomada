import type { Layer, LayerBar } from "./layers";
import type { Frames, Id } from "./types";

/*
 * Changing text and graphics by hand (spec 005). A change to a bar is one to every layer in it, as one edit: these
 * work out which layer gets what. Each layer's change is a LayerPatch; the client turns them into the engine's.
 */

/** A change to one layer; what is absent stays. */
export interface LayerPatch {
  words?: string;
  /** px */
  size?: number;
  /** #rrggbb */
  color?: string;
  x?: number;
  y?: number;
  /** Per cent, about its middle. */
  scale?: number;
  /** 0–100. */
  opacity?: number;
  /** Bigger or smaller by this factor with its place in x and y, as a picture is resized: a text's size, a drawing's scale. */
  grow?: number;
  /** Its time on screen, moved with all it does. */
  shift?: Frames;
  start?: Frames;
  end?: Frames;
}
export interface LayerChange {
  id: Id;
  patch: LayerPatch;
}

/** A layer after a change, as the engine will have it. */
export function patched(l: Layer, p: LayerPatch): Layer {
  const { shift = 0, grow = 1 } = p;
  return {
    ...l,
    ...(p.words !== undefined ? { words: p.words } : {}),
    ...(p.color !== undefined ? { color: p.color } : {}),
    ...(p.x !== undefined ? { x: p.x } : {}),
    ...(p.y !== undefined ? { y: p.y } : {}),
    ...(p.opacity !== undefined ? { opacity: p.opacity } : {}),
    ...(p.size !== undefined ? { size: p.size } : grow !== 1 && l.size !== undefined ? { size: l.size * grow } : {}),
    ...(p.scale !== undefined ? { scale: p.scale } : grow !== 1 && l.kind === "vector" ? { scale: (l.scale ?? 100) * grow } : {}),
    start: p.start ?? l.start + shift,
    end: p.end ?? (l.open ? l.end : l.end + shift),
    ...(p.end !== undefined && l.open ? { open: undefined } : {}),
  } as Layer;
}

/** The layers a bar shows once it has settled: a word's last colour, the last step of a thing drawn in steps. */
export const settledOf = (bar: LayerBar): Layer[] => bar.layers.filter((l) => l.end === bar.end);

const all = (bar: LayerBar, patch: (l: Layer) => LayerPatch): LayerChange[] => bar.layers.map((l) => ({ id: l.id, patch: patch(l) }));

/** What the bar says when it is one text, in however many states or steps; undefined for anything else. */
export function wordsOf(bar: LayerBar): string | undefined {
  const words = bar.layers[0]?.words;
  return words !== undefined && bar.layers.every((l) => l.words === words) ? words : undefined;
}

export const setWords = (bar: LayerBar, words: string): LayerChange[] => all(bar, () => ({ words }));
/** Its size once settled; a state that is bigger or smaller on the way there stays so by as much. */
export function setSize(bar: LayerBar, size: number): LayerChange[] {
  const now = settledOf(bar).at(-1)?.size ?? size;
  return all(bar, (l) => ({ size: ((l.size ?? now) * size) / now }));
}

/** The colour it settles in; one it has only on the way there stays. */
export function setColor(bar: LayerBar, color: string): LayerChange[] {
  const now = settledOf(bar).at(-1)?.color;
  return bar.layers.filter((l) => l.color === now).map((l) => ({ id: l.id, patch: { color } }));
}

/** Where a bar is: the left- and topmost of its layers' places. */
export function placeOf(bar: LayerBar): { x: number; y: number } {
  const now = settledOf(bar);
  return { x: Math.min(...now.map((l) => l.x)), y: Math.min(...now.map((l) => l.y)) };
}

export const moveBy = (bar: LayerBar, dx: number, dy: number): LayerChange[] => all(bar, (l) => ({ ...(dx ? { x: l.x + dx } : {}), ...(dy ? { y: l.y + dy } : {}) }));

/** Bigger or smaller by `factor` about a point of the frame, everything in it keeping its place in the whole. */
export const growAbout = (bar: LayerBar, factor: number, about: { x: number; y: number }): LayerChange[] =>
  all(bar, (l) => ({ grow: factor, x: about.x + (l.x - about.x) * factor, y: about.y + (l.y - about.y) * factor }));

/** One thing's scale, about its own middle; its states and steps keep theirs next to one another. */
export function setScale(bar: LayerBar, scale: number): LayerChange[] {
  const now = settledOf(bar).at(-1)?.scale ?? 100;
  return all(bar, (l) => ({ scale: ((l.scale ?? 100) * scale) / now }));
}

/** The opacity of a bar: its most solid layer's. */
export const opacityOf = (bar: LayerBar): number => Math.max(...bar.layers.map((l) => l.opacity));

/** The most solid of its layers gets `opacity` and the others go with it, so a shade stays lighter than its text. */
export function setOpacity(bar: LayerBar, opacity: number): LayerChange[] {
  const now = opacityOf(bar);
  return all(bar, (l) => ({ opacity: now > 0 ? (l.opacity * opacity) / now : opacity }));
}

/** Everything in it later or earlier, but never before the film begins. */
export function moveInTime(bar: LayerBar, by: Frames): { changes: LayerChange[]; by: Frames } {
  const d = Math.max(by, -bar.start);
  return { by: d, changes: d ? all(bar, () => ({ shift: d })) : [] };
}

/**
 * The bar's start or end at `to`. What reaches that edge moves with it, what would go past it is cut there, and the rest
 * stays. No layer is cut away: each keeps a frame, which is as far as the edge goes.
 */
export function trimTo(bar: LayerBar, edge: "start" | "end", to: Frames): { changes: LayerChange[]; at: Frames } {
  const { layers } = bar;
  if (edge === "start") {
    const at = Math.max(0, Math.min(to, ...layers.map((l) => l.end - 1)));
    return { at, changes: layers.filter((l) => l.start !== at && (l.start === bar.start || l.start < at)).map((l) => ({ id: l.id, patch: { start: at } })) };
  }
  const at = Math.max(to, ...layers.map((l) => l.start + 1));
  return { at, changes: layers.filter((l) => l.end !== at && (l.end === bar.end || l.end > at)).map((l) => ({ id: l.id, patch: { end: at } })) };
}

/** Why a value can't be set by hand: it has keyframes, which are the agent's for now. Moving takes them along. */
export function keyedReason(bar: LayerBar, property: "scale" | "opacity"): string | null {
  return bar.layers.some((l) => l.keyed?.includes(property)) ? `Its ${property} is animated. Ask the agent to change it.` : null;
}
