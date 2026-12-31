import { around, atRest, textOf, type Count } from "./count";
import { barOfGroup, barsFor, fills, graphPlace, groupsOf, isGraph, whatIs, within, type Blend, type Layer, type LayerBar, type LayerGroup, type PartSet, type ScenePart } from "./layers";
import { throughGroups } from "./groupMotion";
import type { Frames, Id, Sequence } from "./types";

/*
 * Changing text and graphics by hand (spec 005). What a person does is a LayerAct on some layers: "20 px to the right",
 * "a frame shorter". What each layer becomes is worked out from the layers as they are when it is applied, so a second
 * change made before the first is saved, or an agent's in between, is never written over. The same change to a group is
 * one to every layer in it, as one edit. The client turns each layer's LayerPatch into the engine's.
 */

interface Point {
  x: number;
  y: number;
}

export type LayerAct =
  | { do: "words"; words: string }
  /** What is given of a number that counts. */
  | { do: "count"; set: Partial<Count> }
  /** When each word arrives, from the layer's start; none: all at once. */
  | { do: "arrive"; times: Frames[] }
  /** px */
  | { do: "size"; size: number }
  /** #rrggbb */
  | { do: "color"; color: string }
  /** Its place, as Properties shows it. */
  | { do: "place"; x?: number; y?: number }
  /** `at`: as a hand did it in the picture at that frame, which a group that moves shows otherwise than the layer's own numbers. */
  | { do: "move"; dx: number; dy: number; at?: Frames }
  /** Bigger or smaller about a point given from its place. */
  | { do: "grow"; by: number; about: Point; at?: Frames }
  /** Degrees clockwise. A group turns about `about`, given from its place; `mids` is each layer's middle from the layer's own. */
  | { do: "turn"; by: number; about?: Point; mids?: Record<Id, Point>; at?: Frames }
  /** To an angle, as it is typed. */
  | { do: "turn"; to: number }
  /** Per cent. A group's is of the size it has now. */
  | { do: "scale"; to: number }
  /** 0–100. `balance`: what each layer had before the whole was faded to nothing. */
  | { do: "opacity"; to: number; balance?: Record<Id, number> }
  | { do: "blend"; to: Blend }
  /** Of a thing in a 3D scene, by its id. */
  | { do: "part"; part: string; set: PartSet }
  /** Not held at a point of a 3D scene any more: it is where its own numbers say again. */
  | { do: "letGo" }
  | { do: "shift"; by: Frames }
  | { do: "trim"; edge: "start" | "end"; by: Frames }
  | { do: "restore"; to: Record<Id, LayerPatch> };

/** Where a layer's animation goes when it is trimmed: what is near the start stays with it, what is near the end with that. */
export interface Retime {
  start: Frames;
  end: Frames;
  to: { start: Frames; end: Frames };
  /** What belongs to the way out, from when to when. */
  out: [Frames, Frames][];
  /** 1, or less when the way in and the way out no longer fit: both are that much shorter. */
  pace: number;
}

/** A change to one layer; what is absent stays. */
export interface LayerPatch {
  /** Of a text with a number in it, the engine's own, with a place for that. */
  words?: string;
  count?: Partial<Omit<Count, "before" | "after">>;
  arrives?: Frames[];
  size?: number;
  tracking?: number;
  color?: string;
  x?: number;
  y?: number;
  /** Per cent, about its middle. */
  scale?: number;
  /** A drawing's own scale, about its place. */
  placed?: number;
  opacity?: number;
  blend?: Blend;
  part?: { id: string; set: PartSet };
  /** Degrees. */
  turn?: number;
  letGo?: true;
  /** Its position keys' values. */
  path?: Point[];
  /** Bigger or smaller by this factor with its place in x and y, as a picture is resized: a text's size, a drawing's scale. */
  grow?: number;
  /** Its time on screen, moved with all it does. */
  shift?: Frames;
  start?: Frames;
  end?: Frames;
  retime?: Retime;
}
export interface LayerChange {
  id: Id;
  patch: LayerPatch;
}

const withSet = (x: ScenePart, set: PartSet): Partial<ScenePart> =>
  "video" in set ? { video: set.video, ...(set.again ? { from: 0 } : {}) } : "material" in set ? { painted: { ...x.painted, [set.material]: set.color } } : { color: set.color };

/** A layer after a change, as the engine will have it. */
export function patched(l: Layer, p: LayerPatch): Layer {
  const { shift = 0, grow = 1 } = p;
  const { words, size, tracking, color, x, y, scale, placed, opacity, turn, path } = p;
  const given = Object.fromEntries(Object.entries({ words, size, tracking, color, x, y, scale, placed, opacity, turn, path }).filter(([, v]) => v !== undefined));
  if (l.count && (words !== undefined || p.count)) {
    const count = { ...l.count, ...p.count, ...(words === undefined ? {} : around(words)) };
    Object.assign(given, { count, words: atRest(count) });
  }
  if (p.arrives) Object.assign(given, { arrives: p.arrives.length ? p.arrives : undefined });
  const [dx, dy] = [(x ?? l.x) - l.x, (y ?? l.y) - l.y];
  return {
    ...l,
    ...(grow !== 1 && l.kind === "text" && l.size !== undefined ? { size: l.size * grow, ...(l.tracking ? { tracking: l.tracking * grow } : {}) } : {}),
    ...(grow !== 1 && l.kind === "vector" ? { scale: (l.scale ?? 100) * grow, placed: (l.placed ?? 1) * grow } : {}),
    ...(l.path && (dx || dy || grow !== 1) ? { path: l.path.map((k) => ({ x: l.x + dx + (k.x - l.x) * grow, y: l.y + dy + (k.y - l.y) * grow })) } : {}),
    ...given,
    ...(p.part && l.parts ? { parts: l.parts.map((x) => (x.id === p.part!.id ? { ...x, ...withSet(x, p.part!.set) } : x)) } : {}),
    ...(p.blend ? { blend: p.blend === "normal" ? undefined : p.blend } : {}),
    start: p.start ?? Math.max(0, l.start + shift),
    end: p.end ?? (l.open ? l.end : l.end + shift),
    ...(p.end !== undefined && l.open ? { open: undefined } : {}),
    ...(p.letGo ? { holds: undefined } : {}),
  } as Layer;
}

/** The layers a bar shows once it has settled: a word's last colour, the last step of a thing drawn in steps. */
export const settledOf = (bar: LayerBar): Layer[] => bar.layers.filter((l) => l.end === bar.end);

const all = (bar: LayerBar, patch: (l: Layer) => LayerPatch): LayerChange[] => bar.layers.map((l) => ({ id: l.id, patch: patch(l) }));

/** What the bar says when it is one text to type, in however many states or steps; undefined for anything else. */
export function wordsOf(bar: LayerBar): string | undefined {
  if (bar.layers.some((l) => l.count)) return undefined;
  const words = bar.layers[0]?.words;
  return words !== undefined && bar.layers.every((l) => l.words === words) ? words : undefined;
}

/** Where a bar is: the left- and topmost of its layers' places, or where its axes lie for a graph, whose layers say little of that. */
export function placeOf(bar: Pick<LayerBar, "layers" | "end">): Point {
  const graph = isGraph(bar.layers) && graphPlace(bar.layers);
  if (graph) return graph;
  const now = bar.layers.filter((l) => l.end === bar.end);
  return { x: Math.min(...now.map((l) => l.x)), y: Math.min(...now.map((l) => l.y)) };
}

/** The opacity of a bar: its most solid layer's. */
export const opacityOf = (bar: LayerBar): number => Math.max(...bar.layers.map((l) => l.opacity));

const moved = (bar: LayerBar, dx: number, dy: number) => all(bar, (l) => ({ ...(dx ? { x: l.x + dx } : {}), ...(dy ? { y: l.y + dy } : {}) }));

/** Bigger or smaller by `by` about a point of the frame, everything in it keeping its place in the whole. */
const grown = (bar: LayerBar, by: number, about: Point) => all(bar, (l) => ({ grow: by, x: about.x + (l.x - about.x) * by, y: about.y + (l.y - about.y) * by }));

/** Everything in it multiplied, so a shade stays lighter than its text, also back from nothing at all. */
function faded(bar: LayerBar, to: number, balance: Record<Id, number> = {}): LayerChange[] {
  const own = opacityOf(bar) > 0 ? (l: Layer) => l.opacity : (l: Layer) => balance[l.id] ?? (Object.keys(balance).length ? 0 : 100);
  const most = Math.max(...bar.layers.map(own)) || 100;
  return all(bar, (l) => ({ opacity: (own(l) * to) / most }));
}

function turned(bar: LayerBar, by: number, about?: Point, mids: Record<Id, Point> = {}): LayerChange[] {
  const [sin, cos] = [Math.sin((by * Math.PI) / 180), Math.cos((by * Math.PI) / 180)];
  const at = placeOf(bar);
  return all(bar, (l) => {
    // Within ±180°: that is how it is said.
    const turn = ((((l.turn ?? 0) + by + 180) % 360) + 360) % 360 - 180;
    const mid = mids[l.id];
    if (!about || !mid) return { turn };
    const [x, y] = [l.x + mid.x - at.x - about.x, l.y + mid.y - at.y - about.y];
    return { turn, x: l.x + x * cos - y * sin - x, y: l.y + x * sin + y * cos - y };
  });
}

/* ---------------------------------------------------------------- time */

/** The words and drawings in a bar, each on its own: a word in two colours is one, each step of a thing drawn in steps too. */
const thingsIn = (bar: LayerBar): LayerBar[] => (bar.items ? bar.items.flatMap(thingsIn) : [bar]);
/** A frame for each thing it is in turn. */
const least = (thing: LayerBar) => new Set(thing.layers.map((l) => l.start)).size;

/** Whether what happens from `a` to `b` belongs to the way out. */
export const isExit = (a: Frames, b: Frames, out: [Frames, Frames][]): boolean => out.some(([x, y]) => a >= x - 1e-6 && b <= y + 1e-6);
/** A time of the film once trimmed. */
export const retimed = (t: Frames, exit: boolean, r: Retime): Frames => (exit ? r.to.end - (r.end - t) * r.pace : r.to.start + (t - r.start) * r.pace);

/** One word or drawing on screen from `start` to `end`: it still arrives and leaves as it did. */
function trimThing(thing: LayerBar, start: Frames, end: Frames): LayerChange[] {
  const states = [...thing.layers].sort((a, b) => a.start - b.start);
  const happens = [
    ...states.flatMap((l) => l.moves ?? []),
    // A change from one state to the next is one moment, also where they overlap or leave a gap.
    ...states.slice(1).map((l, i): [Frames, Frames] => [Math.min(states[i]!.end, l.start), Math.max(states[i]!.end, l.start)]),
  ].sort((a, b) => a[0] - b[0]);
  // What overlaps is one: a word that changes colour while it moves in goes with its movement, in all its states.
  const parts: [Frames, Frames][] = [];
  for (const [a, b] of happens) {
    const last = parts.at(-1);
    if (last && a <= last[1] + 1e-6) last[1] = Math.max(last[1], b);
    else parts.push([a, b]);
  }
  // Out is what is nearer the end than the start. What has no end of its own never leaves.
  const open = states.some((l) => l.open);
  const out = open ? [] : parts.filter(([a, b]) => thing.end - b < a - thing.start);
  let [arrives, leaves] = [0, 0];
  for (const p of parts)
    if (out.includes(p)) leaves = Math.max(leaves, thing.end - p[0]);
    else arrives = Math.max(arrives, p[1] - thing.start);
  const pace = Math.min(1, (end - start) / Math.min(thing.end - thing.start, arrives + leaves || Infinity));
  const retime: Retime = { start: thing.start, end: thing.end, to: { start, end }, out, pace };
  const at = (t: Frames) => (t === thing.start ? start : t === thing.end ? end : Math.min(end, Math.max(start, Math.round(retimed(t, isExit(t, t, out), retime)))));
  const begins = new Map(thing.layers.map((l) => [l.start, Math.min(end - 1, at(l.start))]));
  return thing.layers.map((l) => {
    const from = begins.get(l.start)!;
    // To where the next state begins, when one does as it ends.
    const to = l.open && end === thing.end ? l.end : Math.max(from + 1, l.end === thing.end ? end : (begins.get(l.end) ?? at(l.end)));
    // A word that would arrive when the text is gone would never be seen: they all arrive that much sooner.
    const last = Math.max(0, ...(l.arrives ?? []));
    const arrives = last > 0 && last >= to - from ? l.arrives!.map((t) => Math.floor((t * (to - from - 1)) / last)) : undefined;
    return { id: l.id, patch: { ...(from !== l.start ? { start: from } : {}), ...(to !== l.end ? { end: to } : {}), ...(l.moves?.length ? { retime } : {}), ...(arrives ? { arrives } : {}) } };
  });
}

/** How far an edge of the bar can go of `by`: every layer in it keeps a frame, and none starts before the film. */
export function trimBy(bar: LayerBar, edge: "start" | "end", by: Frames): Frames {
  const things = thingsIn(bar);
  if (edge === "start") return Math.max(0, Math.min(bar.start + by, ...things.map((t) => t.end - least(t)))) - bar.start;
  return Math.max(bar.end + by, ...things.map((t) => t.start + least(t))) - bar.end;
}

/** What reaches the edge moves with it, what would go past it is trimmed there, and the rest stays. */
function trimmed(bar: LayerBar, edge: "start" | "end", wish: Frames): LayerChange[] {
  const by = trimBy(bar, edge, wish);
  if (!by) return [];
  const at = bar[edge] + by;
  return thingsIn(bar).flatMap((t) => {
    if (edge === "start") return t.start === bar.start || t.start < at ? trimThing(t, at, t.end) : [];
    return t.end === bar.end || t.end > at ? trimThing(t, t.start, at) : [];
  });
}

/** Everything in it later or earlier, but never before the film begins. */
export const shiftBy = (bar: LayerBar, by: Frames): Frames => Math.max(by, -bar.start);

/* ---------------------------------------------------------------- all */

/** What `act` makes of each layer of `bar`, by how they are now. */
export function changesTo(bar: LayerBar, act: LayerAct): LayerChange[] {
  const last = settledOf(bar).at(-1)!;
  switch (act.do) {
    case "words":
      return all(bar, () => ({ words: act.words }));
    case "count": {
      const { before, after, ...count } = act.set;
      const says = before !== undefined || after !== undefined;
      return bar.layers.flatMap((l) => (l.count ? [{ id: l.id, patch: { ...(says ? { words: textOf({ ...l.count, ...act.set }) } : {}), ...(Object.keys(count).length ? { count } : {}) } }] : []));
    }
    case "arrive":
      return all(bar, () => ({ arrives: act.times }));
    case "size": {
      // The size it settles in; a state that is bigger or smaller on the way there stays so by as much.
      const now = last.size ?? act.size;
      return all(bar, (l) => ({ size: ((l.size ?? now) * act.size) / now }));
    }
    case "color":
      // The colour it settles in; one it has only on the way there stays, and so do colour keys.
      return bar.layers.filter((l) => l.color === last.color && !l.keys?.color).map((l) => ({ id: l.id, patch: { color: act.color } }));
    case "place": {
      const at = placeOf(bar);
      return moved(bar, (act.x ?? at.x) - at.x, (act.y ?? at.y) - at.y);
    }
    case "move":
      return moved(bar, act.dx, act.dy);
    case "grow": {
      const at = placeOf(bar);
      return grown(bar, act.by, { x: at.x + act.about.x, y: at.y + act.about.y });
    }
    case "turn":
      return "to" in act ? turned(bar, act.to - (last.turn ?? 0)) : turned(bar, act.by, act.about, act.mids);
    case "scale": {
      if (bar.items) return grown(bar, act.to / 100, placeOf(bar));
      const now = last.scale ?? 100;
      return all(bar, (l) => ({ scale: ((l.scale ?? 100) * act.to) / now }));
    }
    case "opacity":
      return faded(bar, act.to, act.balance);
    case "blend":
      return all(bar, () => ({ blend: act.to }));
    case "letGo":
      return bar.layers.filter((l) => l.holds && l.holds.group === undefined).map((l) => ({ id: l.id, patch: { letGo: true } }));
    case "part":
      return bar.layers.filter((l) => l.parts?.some((x) => x.id === act.part)).map((l) => ({ id: l.id, patch: { part: { id: act.part, set: act.set } } }));
    case "shift": {
      const by = shiftBy(bar, act.by);
      return by ? all(bar, () => ({ shift: by })) : [];
    }
    case "trim":
      return trimmed(bar, act.edge, act.by);
    case "restore":
      return bar.layers.filter((l) => act.to[l.id]).map((l) => ({ id: l.id, patch: act.to[l.id]! }));
  }
}

/** What depends on where the layer is seen, or when: by its own numbers this would be saved wrong under a moving group. */
const PLACING: LayerAct["do"][] = ["size", "place", "move", "grow", "turn", "scale"];
/** What the project does to a group as one, its own keys and anchor with it (docs/groups.md). */
const WHOLE: LayerAct["do"][] = ["place", "move", "shift", "trim"];
// ponytail: numbers typed in Properties are refused; what a hand does in the picture says at which frame, and is turned back through the groups (groupMotion.ts).
export function carriedReason(bar: Pick<LayerBar, "layers" | "group">, does: LayerAct["do"]): string | null {
  // In a group that is held they still lie where their numbers say to each other.
  const held = (l: Layer) => l.holds && (l.holds.group === undefined || (bar.group !== undefined && within(l.holds.group, bar.group)));
  if ((does === "place" || does === "move") && bar.layers.some(held)) return bar.layers.every(held) ? HELD : "Something in it is held at a point in a 3D scene. Let go of that first, or ask the chat.";
  if (does !== "shift" && !PLACING.includes(does)) return null;
  // A group moved as a whole takes its own keys along.
  const whole = bar.group !== undefined && WHOLE.includes(does);
  const full = does !== "shift" && filledReason(bar);
  if (full) return full;
  const by = bar.layers.flatMap((l) => Object.entries(l.carried ?? {})).filter(([path]) => !(whole && within(path, bar.group!))).map(([, how]) => how);
  if (by.includes("moves")) return "It moves with its group. Ask the chat to change it.";
  // A group's keys stay at their time of the film: moved to another, it would miss its fade.
  return does === "shift" && by.length ? "It fades with its group. Ask the chat to move it in time." : null;
}

const HELD = "It’s held at a point in a 3D scene. Let go of it to move it, or ask the chat.";
/** Why a hand can't take hold of this in the picture: where it is seen, and how large, is the camera's to say. Null when it can. */
export const heldReason = (bar: Pick<LayerBar, "layers">): string | null =>
  bar.layers.some((l) => l.holds) ? "It’s held at a point in a 3D scene, so it can’t be dragged. Its size is in Properties, and there you can let go of it." : null;

/** Why something that fills the picture has no place or size to change by hand, or null. */
export function filledReason(bar: Pick<LayerBar, "layers">): string | null {
  const l = bar.layers.find(fills);
  if (!l) return null;
  const what = whatIs(l);
  return bar.layers.length === 1 ? "It fills the picture. Ask the chat to move what is in it." : `There is a ${what === "3D scene" ? what : what.toLowerCase()} in it, which fills the picture. Ask the chat to change this.`;
}

/** The bar of these layers as they are now; when they are no bar any more, each of them on its own. */
export function barNow(seq: Pick<Sequence, "layers" | "fps">, ids: readonly Id[]): LayerBar | null {
  const layers = (seq.layers ?? []).filter((l) => ids.includes(l.id));
  if (!layers.length) return null;
  const bar = barsFor(groupsOf(seq.layers!, seq.fps), layers.map((l) => l.id))?.at(-1);
  if (bar) return bar;
  const one = (l: Layer): LayerBar => ({ key: l.id, label: "", start: l.start, end: l.end, layers: [l] });
  return { key: "", label: "", start: Math.min(...layers.map((l) => l.start)), end: Math.max(...layers.map((l) => l.end)), layers, ...(layers.length > 1 ? { items: layers.map(one) } : {}) };
}

/** `act` on the layers `ids` as they are in `seq`. Throws when none of them is there any more. */
type Film = Pick<Sequence, "layers" | "fps" | "layerGroups" | "frame">;

export function changesIn(seq: Film, ids: readonly Id[], act: LayerAct, group?: string): LayerChange[] {
  const bar = group === undefined ? barNow(seq, ids) : barOfGroup(groupsOf(seq.layers ?? [], seq.fps), group);
  if (!bar) throw new Error("It isn’t in the project any more.");
  const seen = "at" in act && act.at !== undefined;
  const why = seen ? null : carriedReason(bar, act.do);
  if (why) throw new Error(why);
  return changesTo(bar, seen ? throughGroups(seq, bar, act, group !== undefined && WHOLE.includes(act.do)) : act);
}

/** The layers of `seq` after `act`. */
export function layersAfter(seq: Film, ids: readonly Id[], act: LayerAct, group?: string): Layer[] {
  const patches = new Map(changesIn(seq, ids, act, group).map((c) => [c.id, c.patch]));
  return seq.layers!.map((l) => (patches.has(l.id) ? patched(l, patches.get(l.id)!) : l));
}

/** A change to a group as one: how far all of it moves, in the frame and in time, or where an edge of it goes. */
export type GroupChange = { dx: number; dy: number } | { by: Frames } | { edge: "start" | "end"; to: Frames };

/** `act` as one change to the whole of `group`. Null when it is one to each layer in it; "nothing" when it changes nothing. */
export function groupChange(seq: Film, group: string, wish: LayerAct): GroupChange | "nothing" | null {
  if (!WHOLE.includes(wish.do)) return null;
  const bar = barOfGroup(groupsOf(seq.layers ?? [], seq.fps), group);
  if (!bar) throw new Error("It isn’t in the project any more.");
  const seen = "at" in wish && wish.at !== undefined;
  const why = seen ? null : carriedReason(bar, wish.do);
  if (why) throw new Error(why);
  const act = seen ? throughGroups(seq, bar, wish, true) : wish;
  if (act.do === "shift") {
    const by = shiftBy(bar, act.by);
    return by ? { by } : "nothing";
  }
  if (act.do === "trim") {
    const by = trimBy(bar, act.edge, act.by);
    return by ? { edge: act.edge, to: bar[act.edge] + by } : "nothing";
  }
  const at = placeOf(bar);
  const [dx, dy] = act.do === "move" ? [act.dx, act.dy] : act.do === "place" ? [(act.x ?? at.x) - at.x, (act.y ?? at.y) - at.y] : [0, 0];
  return dx || dy ? { dx, dy } : "nothing";
}

/** What is set on groups, once `group` has changed as a whole: its keys keep their place on what they move. */
export function groupsAfter(groups: readonly LayerGroup[], group: string, change: GroupChange): LayerGroup[] {
  return groups.map((g) => {
    if (!within(g.path, group)) return g;
    if ("by" in change) return g.keyframes ? { ...g, keyframes: g.keyframes.map((t) => ({ ...t, keys: t.keys.map((k) => ({ ...k, at: k.at + change.by })) }) as typeof t) } : g;
    if (!("dx" in change) || !(g.anchor || g.keyframes)) return g;
    return { ...g, anchor: { x: (g.anchor?.x ?? 0) + change.dx, y: (g.anchor?.y ?? 0) + change.dy } };
  });
}

/** Why a value can't be set by hand: it has keyframes, which are the agent's for now. Moving takes them along. */
export function keyedReason(bar: LayerBar, property: "scale" | "opacity" | "rotation" | "color"): string | null {
  const why = property !== "opacity" && property !== "color" && carriedReason(bar, "turn");
  if (why) return why;
  return bar.layers.some((l) => (l.keys?.[property]?.length ?? 0) > 0) ? `Its ${property === "color" ? "colour" : property} is animated. Ask the chat to change it.` : null;
}

/* ------------------------------------------------- back to how it was */

const LOOK = ["x", "y", "size", "tracking", "scale", "placed", "opacity", "turn", "path"] as const;
type Look = (typeof LOOK)[number];
const AT_REST: Partial<Record<Look, number>> = { tracking: 0, scale: 100, placed: 1, turn: 0 };
const lookOf = (l: Layer, k: Look): unknown => l[k] ?? AT_REST[k];
/** The same, but for what saving rounds. */
const same = (a: unknown, b: unknown): boolean =>
  typeof a === "number" && typeof b === "number" ? Math.abs(a - b) <= 1e-3 * Math.max(1e-3, Math.min(1, Math.abs(a))) + 1e-6 : JSON.stringify(a) === JSON.stringify(b);

/**
 * How layers looked before the first change by hand. Only what a hand changed is remembered, and it is given back only
 * while it is as a hand left it: what an agent has set since is the agent's.
 */
export class HandChanges {
  private readonly was = new Map<Id, Map<Look, { was: unknown; ours: unknown[] }>>();

  /** An edit by hand has turned `before` into `after`. */
  note(before: readonly Layer[], after: readonly Layer[], ids: readonly Id[]): void {
    const now = new Map(after.map((l) => [l.id, l]));
    for (const l of before) {
      const to = now.get(l.id);
      if (!to || !ids.includes(l.id)) continue;
      const looks = this.was.get(l.id) ?? new Map<Look, { was: unknown; ours: unknown[] }>();
      for (const k of LOOK) {
        const [a, b] = [lookOf(l, k), lookOf(to, k)];
        if (same(a, b)) continue;
        const had = looks.get(k);
        if (had && [had.was, ...had.ours].some((v) => same(v, a))) had.ours.push(b);
        else looks.set(k, { was: a, ours: [b] });
      }
      if (looks.size) this.was.set(l.id, looks);
    }
  }

  /** What puts these layers back, or null when there is nothing to put back. */
  back(layers: readonly Layer[]): Record<Id, LayerPatch> | null {
    const out: Record<Id, LayerPatch> = {};
    for (const l of layers)
      for (const [k, { was, ours }] of this.was.get(l.id) ?? []) {
        const now = lookOf(l, k);
        if (was !== undefined && !same(now, was) && ours.some((v) => same(v, now))) out[l.id] = { ...out[l.id], [k]: was };
      }
    return Object.keys(out).length ? out : null;
  }

  clear(): void {
    this.was.clear();
  }
}
