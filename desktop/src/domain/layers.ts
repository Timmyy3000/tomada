import type { Frames, Id, ReferenceTarget } from "./types";

/*
 * Text and graphics layers on the timeline. The engine keeps them beside the clips, in drawing order; a film can have
 * a thousand, so the timeline shows groups that open. The engine stores no groups yet: `groupsOf` reads them from the
 * layers' names, times and drawing order, and nothing else depends on how.
 */

export interface Layer {
  id: Id;
  kind: "text" | "vector";
  /** What a text layer says. */
  words?: string;
  /** On screen for [start, end). */
  start: Frames;
  end: Frames;
  size?: number;
  /** #rrggbb */
  color?: string;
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
  keys?: Partial<Record<"position" | "scale" | "rotation" | "opacity", Frames[]>>;
  /** From when to when anything about it changes, in frames of the film and parts of them. */
  moves?: [Frames, Frames][];
  /** What its motion does and when, in words. */
  animation?: { at: Frames; what: string }[];
  /** Under the clips of this video track (0 is the lowest) and of those above it; absent is over every clip. */
  belowTrack?: number;
  /** Not drawn, in the picture or an export. */
  hidden?: boolean;
  /** Edits skip it. */
  locked?: boolean;
  /** A group of the engine's around it is animated: it "moves" it, so what is seen is not where its own numbers say, or only "fades" it. */
  carried?: "moves" | "fades";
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
  /** One thing drawn anew at each step, as a message that moves: in the picture all of it is picked. */
  steps?: true;
  /** Where a word that is two layers changes colour. */
  colors?: { at: Frames; color: string }[];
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
        const colors = states.filter((l, i) => l.color && l.color !== states[i - 1]?.color).map((l) => ({ at: l.start, color: l.color! }));
        return barOf("item", states[0]!.words!.trim(), inOrder(states), colors.length > 1 ? { colors } : {});
      });
    const drawings = of.filter((l) => !l.words?.trim()).map((l) => barOf("item", say(rest(l)) || say(nameOf(l.id)) || "Graphic", [l]));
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
  let named = groupBy(layers, (l) => `${l.belowTrack ?? ""}|${(nameOf(l.id)[0] ?? l.id).toLowerCase()}`)
    .flatMap((family) => runs(family, (end, next) => next.start <= end + pause))
    .map((run) => raw((nameOf(run[0]!.id)[0] ?? "").toLowerCase(), inOrder(run)));
  const level = (g: Raw) => g.layers[0]!.belowTrack;
  // Drawn in the middle of another, while it shows: a part of it under another name.
  const around = (g: Raw) => named.find((h) => h !== g && h.lo < g.lo && g.hi < h.hi && level(h) === level(g) && overlap(h, g));
  for (const g of [...named].sort((a, b) => a.hi - a.lo - (b.hi - b.lo))) {
    const h = around(g);
    if (h) named = [...named.filter((x) => x !== g && x !== h), raw(h.name, inOrder([...h.layers, ...g.layers]))];
  }
  named.sort((a, b) => a.lo - b.lo);

  // A moment made of numbered parts, as a chat bar and its messages b1, b2, …: those drawn next over it, while it shows,
  // and with them what comes on before the last of them does.
  const groups: LayerBar[] = [];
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

/** The bars that hold a layer, from its group on the timeline down to its own. */
export function pathTo(groups: readonly LayerBar[], id: Id): LayerBar[] {
  const at = groups.find((g) => g.layers.some((l) => l.id === id));
  return at ? [at, ...pathTo(at.items ?? [], id)] : [];
}

/** The bar of exactly these layers, after the bars it is in; null when they are no bar. */
export function barsFor(groups: readonly LayerBar[], ids: readonly Id[]): LayerBar[] | null {
  if (!ids.length) return null;
  const path = pathTo(groups, ids[0]!);
  const at = path.findIndex((b) => b.layers.length === ids.length && b.layers.every((l) => ids.includes(l.id)));
  return at < 0 ? null : path.slice(0, at + 1);
}

const all = (groups: readonly LayerBar[]): LayerBar[] => groups.flatMap((g) => [g, ...all(g.items ?? [])]);

/**
 * What is selected and open once the layers have changed, by an edit, an undo or another branch: a group stays the
 * group, with what it has now. The bar it became is the one with most of its layers; of those one of its own kind, and then the smallest.
 */
export function follow(before: readonly Layer[], after: readonly Layer[], fps: number, selected: Id[], open: string[]): { selected: Id[]; open: string[] } {
  if (before === after || !(selected.length || open.length)) return { selected, open };
  const [old, now] = [groupsOf(before, fps), all(groupsOf(after, fps))];
  const became = (bar: LayerBar): LayerBar | undefined => {
    const ids = new Set(bar.layers.map((l) => l.id));
    let best: LayerBar | undefined;
    let most = 0;
    const kind = (b: LayerBar) => Number(b.key.split(":")[0] === bar.key.split(":")[0]);
    for (const b of now) {
      const n = b.layers.reduce((sum, l) => sum + (ids.has(l.id) ? 1 : 0), 0);
      if (n > most || (n === most && best && (kind(b) - kind(best) || best.layers.length - b.layers.length) > 0)) [best, most] = [b, n];
    }
    return best;
  };
  const live = new Set(after.map((l) => l.id));
  const bar = barsFor(old, selected)?.at(-1);
  const next = bar ? (became(bar)?.layers.map((l) => l.id) ?? []) : selected.filter((id) => live.has(id));
  const opened = all(old).filter((b) => open.includes(b.key)).map((b) => became(b)?.key);
  return { selected: next.length === selected.length && next.every((id, i) => id === selected[i]) ? selected : next, open: [...new Set(opened.filter((k) => k !== undefined))] };
}
