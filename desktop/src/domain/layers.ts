import type { Frames, Id } from "./types";

/*
 * Text and graphics layers on the timeline. The engine keeps them beside the clips, in drawing order; a film can have
 * a thousand, so the timeline shows groups that open. The engine stores no groups: they are read from the layers'
 * names and times here, and nothing else depends on how.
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
  /** Under the clips of this video track (0 is the lowest) and of those above it; absent is over every clip. */
  belowTrack?: number;
  /** Not drawn, in the picture or an export. */
  hidden?: boolean;
  /** Edits skip it. */
  locked?: boolean;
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
  /** What it opens into, one bar per row; absent when there is nothing more to see. */
  items?: LayerBar[];
  /** Where a word that is several layers changes colour. */
  colors?: { at: Frames; color: string }[];
}

export interface LayerRow {
  key: string;
  bars: LayerBar[];
  /** Everything on it. */
  layers: Layer[];
  /** A row of an open group's contents: that group. */
  inside?: LayerBar;
  last?: boolean;
}

/** A pause this long (seconds) within one name starts another group: the same name used again later in the film. */
const GAP_S = 0.6;

/** "line-of-hot-024" → ["line", "of"]: the name without the numbers and the "hot" of a colour change. */
const nameOf = (id: Id): string[] => id.split(/[-_\s]+/).filter((t) => t && !/^\d+$/.test(t) && t.toLowerCase() !== "hot");
const say = (words: string[]) => {
  const s = words.join(" ").trim();
  return s ? s[0]!.toUpperCase() + s.slice(1) : "";
};
const spanOf = (layers: Layer[]) => ({ start: Math.min(...layers.map((l) => l.start)), end: Math.max(...layers.map((l) => l.end)) });

/** What the layers say in the order they come on, each line once: "We are here", or "SAM · editor" for lines under each other. */
function wordsOf(layers: Layer[]): string {
  const said = [...layers].filter((l) => l.words?.trim()).sort((a, b) => a.start - b.start);
  const lines = new Map(said.map((l) => [l.words!.trim(), Math.round(l.y)]));
  return [...lines.keys()].join(new Set(lines.values()).size === lines.size ? " · " : " ");
}

/** Runs of layers with no longer pause between them than `gap` frames. */
function runs(layers: Layer[], gap: Frames): Layer[][] {
  const order = new Map(layers.map((l, i) => [l, i]));
  const out: Layer[][] = [];
  let end = -Infinity;
  for (const l of [...layers].sort((a, b) => a.start - b.start)) {
    if (l.start > end + gap) out.push([]);
    out.at(-1)!.push(l);
    end = Math.max(end, l.end);
  }
  return out.map((run) => run.sort((a, b) => order.get(a)! - order.get(b)!));
}

function groupBy(layers: Layer[], key: (l: Layer) => string): Layer[][] {
  const out = new Map<string, Layer[]>();
  for (const l of layers) {
    const k = key(l);
    const got = out.get(k);
    if (got) got.push(l);
    else out.set(k, [l]);
  }
  return [...out.values()];
}

/** One word, or one drawing, however many layers it is made of. */
function itemOf(layers: Layer[], family: string): LayerBar {
  const { start, end } = spanOf(layers);
  const rest = nameOf(layers[0]!.id);
  if (rest[0] === family && rest.length > 1) rest.shift();
  const colors = layers.filter((l) => l.kind === "text" && l.color).sort((a, b) => a.start - b.start);
  const changes = colors.filter((l, i) => i === 0 || l.color !== colors[i - 1]!.color).map((l) => ({ at: l.start, color: l.color! }));
  return { key: `item:${layers[0]!.id}`, label: wordsOf(layers) || say(rest) || "Graphic", start, end, layers, ...(changes.length > 1 ? { colors: changes } : {}) };
}

/** The timeline's groups, in drawing order by their highest layer, lowest first. */
export function groupsOf(layers: readonly Layer[], fps: number): LayerBar[] {
  const place = new Map(layers.map((l, i) => [l.id, i]));
  const families = groupBy([...layers], (l) => `${l.belowTrack ?? ""}|${(nameOf(l.id)[0] ?? l.id).toLowerCase()}`);
  const groups = families.flatMap((family) =>
    runs(family, Math.round(GAP_S * fps)).map((run): LayerBar => {
      const name = nameOf(run[0]!.id)[0] ?? "";
      const items = groupBy(run, (l) => (l.words?.trim() ? `t:${l.words.trim()}` : `v:${nameOf(l.id).join("-")}`))
        .flatMap((same) => runs(same, Math.round(GAP_S * fps)))
        .map((same) => itemOf(same, name))
        .sort((a, b) => a.start - b.start);
      if (items.length === 1) return { ...items[0]!, label: items[0]!.layers[0]!.words ? items[0]!.label : say([name]) || items[0]!.label };
      return { key: `group:${run[0]!.id}`, label: wordsOf(run) || say([name]) || "Graphics", ...spanOf(run), layers: run, items };
    }),
  );
  const top = (g: LayerBar) => Math.max(...g.layers.map((l) => place.get(l.id)!));
  return groups.sort((a, b) => top(a) - top(b));
}

/**
 * Rows for `groups`, top row first. Two that show at once are on different rows with the one drawn over the other
 * higher; the rest share rows, as clips share a track. An open group's contents follow its row.
 */
export function rowsOf(groups: readonly LayerBar[], open: readonly string[]): LayerRow[] {
  const rows: LayerBar[][] = [];
  for (const g of groups) {
    let at = 0;
    rows.forEach((bars, i) => {
      if (bars.some((b) => b.start < g.end && g.start < b.end)) at = i + 1;
    });
    (rows[at] ??= []).push(g);
  }
  return rows.reverse().flatMap((bars): LayerRow[] => {
    const own: LayerRow = { key: `row:${bars[0]!.key}`, bars: [...bars].sort((a, b) => a.start - b.start), layers: bars.length === 1 ? bars[0]!.layers : bars.flatMap((b) => b.layers) };
    const inside = own.bars
      .filter((b) => b.items && open.includes(b.key))
      .flatMap((b) => b.items!.map((item, i): LayerRow => ({ key: `${b.key}/${item.key}`, bars: [item], layers: item.layers, inside: b, last: i === b.items!.length - 1 })));
    return [own, ...inside];
  });
}

/** The group that holds a layer, and the bar inside it that is the layer's own. */
export function barsWith(groups: readonly LayerBar[], id: Id): { group: LayerBar; item: LayerBar } | null {
  const group = groups.find((g) => g.layers.some((l) => l.id === id));
  return group ? { group, item: group.items?.find((i) => i.layers.some((l) => l.id === id)) ?? group } : null;
}
