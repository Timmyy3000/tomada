import type { Count } from "./count";
import type { Hangs } from "./moments";
import type { Frames, Id, KeyTrack, ReferenceTarget } from "./types";

/*
 * Text and graphics layers on the timeline. The engine keeps them beside the clips, in drawing order; a film can have
 * a thousand, so the timeline shows groups that open: those the project has (docs/groups.md of the engine), and for
 * layers in none, those `groupsOf` reads from their names, times and drawing order.
 */

/** A thing in a 3D scene, or a pose of a character. */
export interface ScenePart {
  /** What the engine calls it; only of a thing in a scene. */
  id?: string;
  name: string;
  what: string;
  /** #rrggbb. Absent for a model that keeps its own colours. */
  color?: string;
  /** Its colour is in keys. */
  colorMoves?: true;
  /** A picture or a video lies on it: its colour shows at the sides, and where that is clear. */
  covered?: true;
  /** The file of Media its surface shows, and the second of that it begins with. */
  video?: Id;
  from?: number;
  /** The model it is. */
  model?: Id;
  /** The colours that were given to single materials of it, by their names in the file. */
  painted?: Record<string, string>;
}

/** What a hand changes of a thing in a scene: the file on its surface (`again`: from its beginning), its colour, or that of one material of its model. */
export type PartSet = { video: Id; again?: true } | { color: string } | { material: string; color: string };

export interface Layer {
  id: Id;
  /** Text and drawings have a place and a size of their own; any other kind fills the picture (`fills`). */
  kind: "text" | "vector" | "scene" | "other";
  /** What it is called where that is neither text nor a graphic: "3D scene", "Effect". */
  what?: string;
  /** What a 3D scene holds, or the poses of a character, by name. */
  parts?: ScenePart[];
  /** What it is of a graph from a formula, as the engine says (docs/plots.md there). */
  graph?: "axes" | "curve" | "point" | "value" | "formula" | "number";
  /** A curve's: from its own x and y to where the graph lies, which is drawn inside it. Absent when the graph has no one place. */
  graphFrom?: { x: number; y: number };
  /** The files of Media it shows, as a video on a part of a scene. */
  shows?: Id[];
  /** What the app has no controls for, as it is stored: only to see that it changed. */
  inside?: string;
  /** Effects on it, by name. */
  effects?: { name: string; off?: true }[];
  /** How it lies on what is below: a Blend, or one this version doesn't know. Absent is normal. */
  blend?: string;
  /** The clip whose picture it sticks to: its position keys were measured from a point of that. */
  follows?: Id;
  /** The 3D scene at a point of which it is held, by itself or with a group round it: its place in the picture is then the camera's to say. */
  holds?: { scene: Id; group?: string };
  /** The moment its start hangs on, and how long after it. */
  startsOn?: { moment: Id; by: Frames };
  /** The same for its end. Its length goes by `end`: where the moment lies before its start, it keeps the one it had. */
  endsOn?: { moment: Id; by: Frames };
  /** Its keys that hang on a moment, at frames of the film. */
  tied?: Hangs[];
  /** What a text layer says. */
  words?: string;
  /** The number in it that counts; `words` has the one it ends at. */
  count?: Count;
  /** When its words arrive one by one, in frames and parts of them from `start` (domain/arrivals.ts). Absent: all at once. */
  arrives?: Frames[];
  /** On screen for [start, end). */
  start: Frames;
  end: Frames;
  size?: number;
  /** #rrggbb. Of one with colour keys the last, which it settles in. */
  color?: string;
  /** The colours its keys go through, when it changes: see `keys`. */
  colors?: string[];
  x: number;
  y: number;
  /** 0–100. */
  opacity: number;
  /** Per cent; absent is 100. */
  scale?: number;
  /** It has no end of its own: it is there to the end of the film. */
  open?: true;
  /** px between letters. */
  tracking?: number;
  /** A drawing's own scale, which `scale` is on top of; 1 when absent. */
  placed?: number;
  /** Degrees clockwise about its middle. */
  turn?: number;
  /** Where its position keys put it, when it has any. */
  path?: { x: number; y: number }[];
  /** When its keyframes are, by property. One fixed value for all of its time isn't there. */
  keys?: Partial<Record<"position" | "scale" | "rotation" | "opacity" | "color", Frames[]>>;
  /** From when to when anything about it changes, in frames of the film and parts of them. */
  moves?: [Frames, Frames][];
  /** What its motion does and when, in words. */
  animation?: { at: Frames; what: string }[];
  /** Under the clips of this video track (0 is the lowest) and of those above it; absent is over every clip. */
  belowTrack?: number;
  /** The group the project keeps it in: names from the outermost in, with a slash between. */
  group?: string;
  /** The outermost of those, where it holds clips or captions too: the timeline shows that as a bar of its own (parts.ts). */
  part?: string;
  /** Not drawn, in the picture or an export: by itself, or with a group it is in. */
  hidden?: boolean;
  /** Edits skip it: by itself, or with a group it is in. */
  locked?: boolean;
  /** The outermost group it is hidden or locked with, and whether it would be by itself too. */
  held?: Partial<Record<LayerFlag, { by: string; own: boolean }>>;
  /** The groups around it that are animated, by path: one "moves" it, so what is seen is not where its own numbers say, or only "fades" it. */
  carried?: Record<string, "moves" | "fades">;
}

export type Blend = "normal" | "add" | "screen" | "multiply";
export const BLENDS: { value: Blend; label: string }[] = [
  { value: "normal", label: "Normal" },
  { value: "add", label: "Add" },
  { value: "screen", label: "Screen" },
  { value: "multiply", label: "Multiply" },
];

/** What a layer is, in a word. */
export const whatIs = (l: Pick<Layer, "kind" | "what">): string => l.what ?? (l.kind === "text" ? "Text" : l.kind === "scene" ? "3D scene" : "Graphic");
/** What all of these are, or undefined when they differ. */
export const whatAll = (layers: readonly Layer[]): string | undefined => (layers.length && layers.every((l) => whatIs(l) === whatIs(layers[0]!)) ? whatIs(layers[0]!) : undefined);
/** Whether these are a graph from a formula, as the engine says: its curve with more of its group, and nothing from elsewhere. */
export const isGraph = (layers: readonly Layer[]): boolean => {
  const group = layers.length > 1 ? layers.find((l) => l.graph === "curve")?.group : undefined;
  return group !== undefined && layers.every((l) => within(l.group, group));
};
/** Where a graph lies, or undefined when it has no one place. */
export function graphPlace(layers: readonly Layer[]): { x: number; y: number } | undefined {
  const [at, ...more] = layers.filter((l) => l.graph === "curve").map((l) => l.graphFrom && { x: l.x + l.graphFrom.x, y: l.y + l.graphFrom.y });
  return at && more.every((o) => o && Math.abs(o.x - at.x) < 0.01 && Math.abs(o.y - at.y) < 0.01) ? at : undefined;
}
/** Whether it fills the picture, with no place or size of its own to change. */
export const fills = (l: Pick<Layer, "kind">): boolean => l.kind === "scene" || l.kind === "other";

export type LayerFlag = "hidden" | "locked";
const FLAGS = ["hidden", "locked"] as const;

/** What is set on a group as a whole. */
export interface LayerGroup {
  path: string;
  hidden?: true;
  locked?: true;
  /** What it scales and turns about, in frame pixels from the middle; absent is the middle. */
  anchor?: { x: number; y: number };
  /** Keys that move, scale, turn and fade all of it, on top of what each layer does. `at` is a frame of the film. */
  keyframes?: KeyTrack[];
  /** Those that hang on a moment. */
  tied?: Hangs[];
  /** The clip whose picture it sticks to, as a layer's. */
  follows?: Id;
  /** The 3D scene at a point of which all of it is held. */
  holds?: { scene: Id };
}

/** A group's own name, without those it is in. */
export const groupName = (path: string) => path.slice(path.lastIndexOf("/") + 1);
/** Whether `path` is `group` or a group in it. */
export const within = (path: string | undefined, group: string) => path === group || !!path?.startsWith(`${group}/`);
/** Whether something is hidden (or locked) with a group it is in. */
export const heldBy = (groups: readonly LayerGroup[] | undefined, path: string | undefined, flag: LayerFlag): boolean => path !== undefined && !!groups?.some((g) => g[flag] && within(path, g.path));
/** Hidden or locked by itself, whatever its groups are. */
export const ownState = (l: Layer, flag: LayerFlag): boolean => l.held?.[flag]?.own ?? !!l[flag];

/** The layers as their groups make them: hidden, locked and carried along. */
export function withGroups(layers: readonly Layer[], groups: readonly LayerGroup[]): Layer[] {
  return layers.map((l) => {
    const { hidden: _h, locked: _l, held: _held, carried: _c, ...rest } = l;
    const out: Layer = rest;
    for (const flag of FLAGS) {
      const own = ownState(l, flag);
      // A path is longer than the one of a group around it.
      const by = groups.filter((g) => g[flag] && within(l.group, g.path)).sort((a, b) => a.path.length - b.path.length)[0]?.path;
      if (own || by) out[flag] = true;
      if (by) out.held = { ...out.held, [flag]: { by, own } };
    }
    if (l.holds?.group !== undefined) delete out.holds;
    const round = groups.find((g) => g.holds && within(l.group, g.path));
    if (round) out.holds = { ...round.holds!, group: round.path };
    const moving = groups.filter((g) => g.keyframes?.length && within(l.group, g.path));
    if (moving.length) out.carried = Object.fromEntries(moving.map((g) => [g.path, g.keyframes!.some((k) => k.property !== "opacity") ? "moves" : "fades"]));
    return out;
  });
}

/** Some layers and whole groups to hide or lock. */
export interface LayerTargets {
  ids: readonly Id[];
  groups?: readonly string[];
}

/**
 * What hiding or locking changes, by group and by layer. A group is hidden as one, and its layers keep their own; shown
 * again, all of it shows, so what was hidden in it by itself goes too.
 */
export function flagged(layers: readonly Layer[], groups: readonly LayerGroup[], { ids, groups: paths = [] }: LayerTargets, patch: Partial<Record<LayerFlag, boolean>>) {
  const onGroups = new Map<string, Partial<Record<LayerFlag, boolean>>>();
  const onLayers = new Map<Id, Partial<Record<LayerFlag, boolean>>>();
  const put = <K>(to: Map<K, Partial<Record<LayerFlag, boolean>>>, k: K, flag: LayerFlag, v: boolean) => to.set(k, { ...to.get(k), [flag]: v });
  for (const flag of FLAGS) {
    const v = patch[flag];
    if (v === undefined) continue;
    const is = (path: string) => !!groups.find((g) => g.path === path)?.[flag];
    for (const path of paths) {
      if (is(path) !== v) put(onGroups, path, flag, v);
      if (v) continue;
      for (const g of groups) if (g[flag] && g.path !== path && within(g.path, path)) put(onGroups, g.path, flag, false);
      for (const l of layers) if (within(l.group, path) && ownState(l, flag)) put(onLayers, l.id, flag, false);
    }
    for (const l of layers) if (ids.includes(l.id) && ownState(l, flag) !== v) put(onLayers, l.id, flag, v);
  }
  return { onGroups, onLayers };
}

/** Whether these layers are hidden (or locked): all, none, or some of them. */
export function stateOf(layers: readonly Layer[], key: "hidden" | "locked"): boolean | "mixed" {
  const on = layers.filter((l) => l[key]).length;
  return on === 0 ? false : on === layers.length || "mixed";
}

export interface LayerBar {
  key: string;
  label: string;
  start: Frames;
  end: Frames;
  /** In drawing order, lowest first. */
  layers: Layer[];
  /** What it opens into, lowest first, but the words of one line so that the first is on top; absent when it is one thing. */
  items?: LayerBar[];
  /** The group of the project it is, by its path. */
  group?: string;
  /** One thing drawn anew at each step, as a message that moves: in the picture all of it is picked. */
  steps?: true;
  /** Where a word that is two layers changes colour. `until`: the one it has by then, when keys change it on the way. */
  colors?: { at: Frames; color: string; until?: string }[];
}

export interface LayerRow {
  key: string;
  bars: LayerBar[];
  /** Everything on it. */
  layers: Layer[];
  /** A row of an open group's contents: that group, and how many groups it is in. */
  inside?: LayerBar;
  depth: number;
  /** The last of an open top group's rows. */
  last?: boolean;
  /** Its open groups, and how many of the rows after it hold what is in each, in turn. */
  opened?: { bar: LayerBar; rows: number }[];
}

/** Layers as the agent is pointed at them: by the name on the timeline, and each by its id with its own time. */
export const layersTarget = (label: string, layers: readonly Layer[]): ReferenceTarget => ({
  kind: "layers",
  label,
  start: Math.min(...layers.map((l) => l.start)),
  end: Math.max(...layers.map((l) => l.end)),
  layers: layers.map((l) => ({ id: l.id, ...(l.words ? { words: l.words } : {}), start: l.start, end: l.end })),
});

/** A pause this long (seconds) within one name starts another group: the same name used again later in the film. */
const GAP_S = 0.6;
/** This many steps of one thing get a bar of their own that opens. */
const STEPS = 3;

/** "line-of-hot-024" → ["line", "of"]: the name without the numbers and the "hot" of a colour change. */
const nameOf = (id: Id): string[] => id.split(/[-_\s]+/).filter((t) => t && !/^\d+$/.test(t) && t.toLowerCase() !== "hot");
const say = (words: string[]) => {
  const s = words.join(" ").trim();
  return s ? s[0]!.toUpperCase() + s.slice(1) : "";
};
const spanOf = (layers: readonly Layer[]) => layers.reduce((s, l) => ({ start: Math.min(s.start, l.start), end: Math.max(s.end, l.end) }), { start: Infinity, end: -Infinity });
const overlap = (a: { start: Frames; end: Frames }, b: { start: Frames; end: Frames }) => a.start < b.end && b.start < a.end;
const wordsIn = (b: LayerBar) => b.layers[0]!.words?.trim() || "";

function groupBy<T>(of: readonly T[], key: (t: T) => string): T[][] {
  const out = new Map<string, T[]>();
  for (const t of of) {
    const k = key(t);
    const got = out.get(k);
    if (got) got.push(t);
    else out.set(k, [t]);
  }
  return [...out.values()];
}

/** Runs of `of` in time order, a new one where `next` doesn't follow on what came before. */
function runs<T extends { start: Frames; end: Frames }>(of: readonly T[], follows: (end: Frames, next: T) => boolean): T[][] {
  const out: T[][] = [];
  let end = -Infinity;
  for (const t of [...of].sort((a, b) => a.start - b.start)) {
    if (!out.length || !follows(end, t)) out.push([]);
    out.at(-1)!.push(t);
    end = Math.max(end, t.end);
  }
  return out;
}

/** The line a text is on: its height in the frame. Texts turned alike were turned together, and are read as one line. */
const lineOf = (b: LayerBar): string => (b.layers[0]!.turn ? `turned ${Math.round(b.layers[0]!.turn)}` : String(Math.round(b.layers[0]!.y)));

/** What the words say, in the order they come on: "We are here", or "SAM · editor" for lines under each other. */
function sentence(texts: LayerBar[]): string {
  const said = [...texts].sort((a, b) => a.start - b.start || a.layers[0]!.y - b.layers[0]!.y || a.layers[0]!.x - b.layers[0]!.x);
  // A counter says only where it ends.
  const kept = said.filter((t, i) => !(/^\d+$/.test(wordsIn(t)) && said[i + 1] && /^\d+$/.test(wordsIn(said[i + 1]!))));
  const lines = new Set(kept.map(lineOf));
  return kept.map(wordsIn).join(lines.size === kept.length ? " · " : " ");
}

/** What an eye or a lock on these bars acts on: a group of the project as one, and else each layer. */
export const targetsOf = (bars: readonly LayerBar[]): LayerTargets => ({
  ids: bars.filter((b) => b.group === undefined).flatMap((b) => b.layers.map((l) => l.id)),
  groups: bars.flatMap((b) => (b.group === undefined ? [] : [b.group])),
});

/** The outermost group whose bar a layer is under: not the part of the film it is in, which has a bar of its own. */
const shownIn = (l: Layer): string | undefined => (l.group === undefined || l.group === l.part ? undefined : l.group.split("/", l.part === undefined ? 1 : 2).join("/"));

/** The groups of one film, worked out once for all who show them. */
const known = new WeakMap<readonly Layer[], { fps: number; groups: LayerBar[] }>();

/** The timeline's groups, in drawing order by their highest layer, lowest first. */
export function groupsOf(layers: readonly Layer[], fps: number): LayerBar[] {
  const had = known.get(layers);
  if (had?.fps === fps) return had.groups;
  const groups = workOut(layers, fps);
  known.set(layers, { fps, groups });
  return groups;
}

function workOut(layers: readonly Layer[], fps: number): LayerBar[] {
  const place = new Map(layers.map((l, i) => [l, i]));
  const at = (l: Layer) => place.get(l)!;
  const inOrder = (of: Layer[]) => [...of].sort((a, b) => at(a) - at(b));
  const top = (b: LayerBar) => at(b.layers.at(-1)!);
  const barOf = (key: string, label: string, of: Layer[], more: Partial<LayerBar> = {}): LayerBar => ({ key: `${key}:${of[0]!.id}`, label, ...spanOf(of), layers: of, ...more });

  /** What a bar holds, as the timeline lists it: by drawing order, and the words of one line as they are read. */
  const ordered = (items: LayerBar[]): LayerBar[] => {
    const out = [...items].sort((a, b) => top(a) - top(b));
    const texts = out.filter((b) => wordsIn(b));
    for (const line of groupBy(texts, lineOf)) {
      const slots = line.map((b) => out.indexOf(b));
      // One at a time in the same place: as they come on. Together: from left to right.
      const inTurn = runs(line, (end, next) => next.start < end).length === line.length;
      const read = [...line].sort((a, b) => (inTurn || a.layers[0]!.turn ? 0 : b.layers[0]!.x - a.layers[0]!.x) || b.start - a.start);
      slots.forEach((slot, i) => (out[slot] = read[i]!));
    }
    return out;
  };

  /** Layers that belong together as bars: a word, or a drawing, or one of them in many steps. */
  const pieces = (of: Layer[], family: string): LayerBar[] => {
    const rest = (l: Layer) => {
      const name = nameOf(l.id);
      return name[0]?.toLowerCase() === family ? name.slice(1) : name;
    };
    // One word in two states, as orange and then white: the same words in the same place, one following on the other.
    const words = groupBy(of.filter((l) => l.words?.trim()), (l) => `${l.words!.trim()}|${Math.round(l.x)}|${Math.round(l.y)}`)
      .flatMap((same) => runs(same, (end, next) => next.start <= end))
      .map((states) => {
        // One with colour keys begins with the first of them, and ends with its `color`.
        const colors: NonNullable<LayerBar["colors"]> = [];
        for (const [i, l] of states.entries()) {
          const color = l.colors?.[0] ?? l.color;
          if (color && color !== states[i - 1]?.color) colors.push({ at: l.start, color, ...(l.colors ? { until: l.color! } : {}) });
          else if (l.colors) colors.at(-1)!.until = l.color!;
        }
        return barOf("item", states[0]!.words!.trim(), inOrder(states), colors.length > 1 ? { colors } : {});
      });
    const drawings = of.filter((l) => !l.words?.trim()).map((l) => barOf("item", say(rest(l)) || say(nameOf(l.id)) || whatIs(l), [l]));
    /** Several of the same thing under one bar that opens. */
    const together = (same: LayerBar[], steps: boolean) => barOf("steps", same[0]!.label, inOrder(same.flatMap((b) => b.layers)), { items: ordered(same), ...(steps ? { steps: true as const } : {}) });
    const follows = (end: Frames, next: LayerBar) => Math.abs(next.start - end) <= 1;
    const said = groupBy(words, wordsIn).flatMap((same) => runs(same, follows).flatMap((run) => (run.length < STEPS ? run : [together(run, true)])));
    const drawn = groupBy(drawings, (b) => (rest(b.layers[0]!).length ? rest(b.layers[0]!).join(" ") : b.key)).flatMap((same) => (same.length < STEPS ? same : [together(same, runs(same, follows).length === 1)]));
    // A drawing named after a word goes with it: "verb-ask-dot" with the "Ask" of "verb-ask".
    const out = [...drawn];
    for (const t of said) {
      const own = rest(t.layers[0]!).join(" ").toLowerCase();
      const with_ = own ? out.filter((d) => rest(d.layers[0]!).join(" ").toLowerCase().startsWith(`${own} `) && overlap(d, t)) : [];
      if (!with_.length) out.push(t);
      else out.splice(0, out.length, ...out.filter((d) => !with_.includes(d)), barOf("with", t.label, inOrder([t, ...with_].flatMap((b) => b.layers)), { items: ordered([t, ...with_]) }));
    }
    return out;
  };
  const textsIn = (b: LayerBar): LayerBar[] => (b.items && !b.steps ? b.items.flatMap(textsIn) : wordsIn(b) || b.layers.some((l) => l.words) ? [b] : []).filter((t) => wordsIn(t));

  /** A group of the project, however its layers lie among others: the groups in it, and what is in it itself. */
  const stored = (path: string, of: Layer[]): LayerBar => {
    const deeper = groupBy(of.filter((l) => l.group !== path), (l) => l.group!.split("/", path.split("/").length + 1).join("/"));
    const own = of.filter((l) => l.group === path);
    if (own.some((l) => l.graph === "curve")) {
      // Its numbers are one line that opens, and what is drawn goes by what it is: the group's name says the rest.
      const numbers = own.filter((l) => l.graph === "number");
      const drawn = own.filter((l) => l.graph && l.graph !== "number" && !l.words?.trim());
      const label = (l: Layer) => {
        const alike = drawn.filter((d) => d.graph === l.graph);
        return `${say([l.graph!])}${alike.length > 1 ? ` ${alike.indexOf(l) + 1}` : ""}`;
      };
      const items = [
        ...deeper.map((in_) => stored(in_[0]!.group!.split("/", path.split("/").length + 1).join("/"), in_)),
        ...drawn.map((l) => barOf("item", label(l), [l])),
        ...pieces(own.filter((l) => !drawn.includes(l) && (l.graph !== "number" || numbers.length === 1)), ""),
        ...(numbers.length > 1 ? [barOf("numbers", "Numbers", numbers, { items: ordered(pieces(numbers, "")) })] : []),
      ];
      return { ...barOf("stored", groupName(path), of, { items: ordered(items), group: path }), key: `stored:${path}` };
    }
    const items = [...deeper.map((in_) => stored(in_[0]!.group!.split("/", path.split("/").length + 1).join("/"), in_)), ...pieces(own, "")];
    return { ...barOf("stored", groupName(path), of, { items: ordered(items), group: path }), key: `stored:${path}` };
  };

  interface Raw {
    name: string;
    layers: Layer[];
    lo: number;
    hi: number;
    start: Frames;
    end: Frames;
  }
  const raw = (name: string, of: Layer[]): Raw => ({ name, layers: of, lo: at(of[0]!), hi: at(of.at(-1)!), ...spanOf(of) });
  const group = (g: Raw, label?: string): LayerBar => {
    const items = pieces(g.layers, g.name);
    if (items.length === 1) return { ...items[0]!, label: items[0]!.layers.some((l) => l.words) ? items[0]!.label : say(nameOf(g.layers[0]!.id)) || items[0]!.label };
    return barOf("group", label ?? (sentence(items.flatMap(textsIn)) || say([g.name]) || "Graphics"), g.layers, { items: ordered(items) });
  };

  // The same first name, without a pause.
  const pause = Math.round(GAP_S * fps);
  let named = groupBy(layers.filter((l) => shownIn(l) === undefined), (l) => `${l.belowTrack ?? ""}|${l.part ?? ""}|${(nameOf(l.id)[0] ?? l.id).toLowerCase()}`)
    .flatMap((family) => runs(family, (end, next) => next.start <= end + pause))
    .map((run) => raw((nameOf(run[0]!.id)[0] ?? "").toLowerCase(), inOrder(run)));
  const level = (g: Raw) => `${g.layers[0]!.belowTrack ?? ""}|${g.layers[0]!.part ?? ""}`;
  // Drawn in the middle of another, while it shows: a part of it under another name.
  const around = (g: Raw) => named.find((h) => h !== g && h.lo < g.lo && g.hi < h.hi && level(h) === level(g) && overlap(h, g));
  for (const g of [...named].sort((a, b) => a.hi - a.lo - (b.hi - b.lo))) {
    const h = around(g);
    if (h) named = [...named.filter((x) => x !== g && x !== h), raw(h.name, inOrder([...h.layers, ...g.layers]))];
  }
  named.sort((a, b) => a.lo - b.lo);

  // A moment made of numbered parts, as a chat bar and its messages b1, b2, …: those drawn next over it, while it shows,
  // and with them what comes on before the last of them does.
  const groups: LayerBar[] = groupBy(layers.filter((l) => shownIn(l) !== undefined), (l) => shownIn(l)!).map((of) => stored(shownIn(of[0]!)!, of));
  for (let i = 0; i < named.length; i++) {
    const g = named[i]!;
    const over: Raw[] = [];
    for (let j = i + 1; j < named.length && level(named[j]!) === level(g) && named[j]!.start >= g.start && named[j]!.end <= g.end; j++) over.push(named[j]!);
    const series = /^(\D+)\d+$/.exec(over[0]?.name ?? "")?.[1];
    const parts = series ? over.filter((o) => /^(\D+)\d+$/.exec(o.name)?.[1] === series) : [];
    if (new Set(parts.map((p) => p.name)).size < 2) {
      groups.push(group(g));
      continue;
    }
    const lastOn = Math.max(...parts.map((p) => p.start));
    const until = over.findIndex((o) => !parts.includes(o) && o.start >= lastOn);
    const mine = until < 0 ? over : over.slice(0, until);
    // Its first part goes by its whole name, "Chat bar"; one that is only a row of groups gives them up to it.
    const own = group(g, say(nameOf(g.layers[0]!.id)));
    const items = mine.map((o) => group(o)).flatMap((b) => (b.items && !b.steps && b.items.every((x) => x.items) && b.items.every((x, n) => b.items!.every((y, m) => m <= n || !overlap(x, y))) ? b.items : [b]));
    groups.push(barOf("moment", say([g.name]) || own.label, inOrder([g, ...mine].flatMap((o) => o.layers)), { items: ordered([own, ...items]) }));
    i += mine.length;
  }
  return groups.sort((a, b) => top(a) - top(b));
}

/**
 * Rows for `groups`, top row first. Two that show at once are on different rows with the one drawn over the other
 * higher; the rest share rows, as clips share a track. An open group's contents follow its row, in rows of their own.
 */
export function rowsOf(groups: readonly LayerBar[], open: readonly string[], inside?: LayerBar, depth = 0): LayerRow[] {
  const rows: LayerBar[][] = [];
  for (const g of groups) {
    let at = 0;
    rows.forEach((bars, i) => {
      if (bars.some((b) => overlap(b, g))) at = i + 1;
    });
    (rows[at] ??= []).push(g);
  }
  return rows.reverse().flatMap((unsorted): LayerRow[] => {
    const bars = [...unsorted].sort((a, b) => a.start - b.start);
    const own: LayerRow = { key: `${inside?.key ?? "row"}/${unsorted[0]!.key}`, bars, layers: bars.length === 1 ? bars[0]!.layers : bars.flatMap((b) => b.layers), depth, ...(inside ? { inside } : {}) };
    const contents = bars.filter((b) => b.items && open.includes(b.key)).map((bar) => ({ bar, rows: rowsOf(bar.items!, open, bar, depth + 1) }));
    if (contents.length) own.opened = contents.map((c) => ({ bar: c.bar, rows: c.rows.length }));
    if (depth === 0) for (const c of contents) c.rows.at(-1)!.last = true;
    return [own, ...contents.flatMap((c) => c.rows)];
  });
}

/** What a group of the project holds, as its bar; null when it holds nothing. */
export const barOfGroup = (groups: readonly LayerBar[], path: string): LayerBar | null => all(groups).find((b) => b.group === path) ?? null;

/** The bars that hold a layer, from its group on the timeline down to its own. */
export function pathTo(groups: readonly LayerBar[], id: Id): LayerBar[] {
  const at = groups.find((g) => g.layers.some((l) => l.id === id));
  return at ? [at, ...pathTo(at.items ?? [], id)] : [];
}

/** The bar of exactly these layers, after the bars it is in; the innermost, as a group can hold one word alone, unless `key` says which was meant. Null when they are no bar. */
export function barsFor(groups: readonly LayerBar[], ids: readonly Id[], key?: string | null): LayerBar[] | null {
  if (!ids.length) return null;
  const path = pathTo(groups, ids[0]!);
  const theirs = (b: LayerBar) => b.layers.length === ids.length && b.layers.every((l) => ids.includes(l.id));
  const meant = path.findIndex((b) => b.key === key && theirs(b));
  const at = meant < 0 ? path.findLastIndex(theirs) : meant;
  return at < 0 ? null : path.slice(0, at + 1);
}

const all = (groups: readonly LayerBar[]): LayerBar[] => groups.flatMap((g) => [g, ...all(g.items ?? [])]);

/**
 * What is selected and open once the layers have changed, by an edit, an undo or another branch: a group stays the
 * group, with what it has now. The bar it became is the one with most of its layers; of those one of its own kind, and then the smallest.
 */
export function follow(before: readonly Layer[], after: readonly Layer[], fps: number, selected: Id[], open: string[], key: string | null = null): { selected: Id[]; open: string[]; key: string | null } {
  if (before === after || !(selected.length || open.length)) return { selected, open, key };
  const [old, now] = [groupsOf(before, fps), all(groupsOf(after, fps))];
  const became = (bar: LayerBar): LayerBar | undefined => {
    const ids = new Set(bar.layers.map((l) => l.id));
    let best: LayerBar | undefined;
    let most = 0;
    // A group and the one word in it hold the same: the one of the same name is it, else one of its kind.
    const kind = (b: LayerBar) => Number(b.key === bar.key) + Number(b.key.split(":")[0] === bar.key.split(":")[0]);
    for (const b of now) {
      const n = b.layers.reduce((sum, l) => sum + (ids.has(l.id) ? 1 : 0), 0);
      if (n > most || (n === most && best && (kind(b) - kind(best) || best.layers.length - b.layers.length) > 0)) [best, most] = [b, n];
    }
    return best;
  };
  const live = new Set(after.map((l) => l.id));
  const bar = barsFor(old, selected, key)?.at(-1);
  const to = bar && became(bar);
  const next = bar ? (to?.layers.map((l) => l.id) ?? []) : selected.filter((id) => live.has(id));
  const opened = all(old).filter((b) => open.includes(b.key)).map((b) => became(b)?.key);
  return { selected: next.length === selected.length && next.every((id, i) => id === selected[i]) ? selected : next, open: [...new Set(opened.filter((k) => k !== undefined))], key: to?.key ?? null };
}
