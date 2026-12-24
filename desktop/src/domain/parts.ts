import { cuesOf } from "./captions";
import { groupChange, groupsAfter, layersAfter } from "./layerEdits";
import { groupsOf, withGroups, within, type Layer, type LayerTargets } from "./layers";
import type { Clip, Cue, Frames, Id, Sequence } from "./types";

/*
 * A part of the film that goes as one: a group of the project (docs/groups.md) with clips or captions in it, and text and
 * graphics too. Its name is its only id. What is in it stays on its own tracks, so the timeline shows it as a bar of its
 * own above them. Groups of nothing but text and graphics are bars among the layers (layers.ts).
 */

export interface Part {
  /** Its name. */
  path: string;
  start: Frames;
  end: Frames;
  clips: Clip[];
  cues: Cue[];
  layers: Layer[];
  /** What is in it as a person counts: a picture with its sound is one. */
  count: number;
  hidden: boolean;
  locked: boolean;
}

const end = (c: Clip) => c.start + c.duration;
/** The outermost group of a path. */
const top = (path: string | undefined) => path?.split("/", 1)[0];
const known = new WeakMap<Sequence, Part[]>();

/** The parts of the film, by when they begin. */
export function partsOf(seq: Sequence): Part[] {
  const had = known.get(seq);
  if (had) return had;
  const cues = cuesOf(seq);
  const names = [...new Set([...seq.clips, ...cues].flatMap((c) => top(c.group) ?? []))];
  const parts = names.map((path): Part => {
    const mine = (o: { group?: string }) => within(o.group, path);
    const [clips, captions, layers] = [seq.clips.filter(mine), cues.filter(mine), (seq.layers ?? []).filter(mine)];
    const set = seq.layerGroups?.find((g) => g.path === path);
    return {
      path,
      start: Math.min(...[...clips, ...captions, ...layers].map((o) => o.start)),
      end: Math.max(...clips.map(end), ...[...captions, ...layers].map((o) => o.end)),
      clips,
      cues: captions,
      layers,
      count: new Set(clips.map((c) => c.linkId ?? c.id)).size + captions.length + layers.length,
      hidden: !!set?.hidden,
      locked: !!set?.locked,
    };
  });
  parts.sort((a, b) => a.start - b.start || a.end - b.end);
  known.set(seq, parts);
  return parts;
}
export const partNamed = (seq: Sequence, path: string | null | undefined): Part | undefined => (path == null ? undefined : partsOf(seq).find((p) => p.path === path));
/** The part something is in, by its group. */
export const partIn = (seq: Sequence, group: string | undefined): Part | undefined => partNamed(seq, top(group));

/**
 * The group a change to text and graphics is one to. None where it holds clips or captions too: moved, trimmed or removed
 * as a group, those would go with it, and the person has only the text in hand.
 */
export const layersOnly = (seq: Sequence, group: string | undefined): string | undefined =>
  group !== undefined && [...seq.clips, ...cuesOf(seq)].some((o) => within(o.group, group)) ? undefined : group;

/** The same for an eye or a lock: a group with clips or captions in it gives way to its text and graphics, one by one. */
export function layerTargets(seq: Sequence, { ids, groups = [] }: LayerTargets): LayerTargets {
  const mixed = groups.filter((g) => layersOnly(seq, g) === undefined);
  if (!mixed.length) return { ids, groups };
  return { ids: [...ids, ...(seq.layers ?? []).filter((l) => mixed.some((g) => within(l.group, g))).map((l) => l.id)], groups: groups.filter((g) => !mixed.includes(g)) };
}

/** Parts side by side on as few rows as they need: two that show at once are on two. */
export function lanesOf(parts: readonly Part[]): Part[][] {
  const lanes: Part[][] = [];
  for (const p of parts) {
    const at = lanes.find((lane) => lane.every((o) => o.end <= p.start || p.end <= o.start));
    if (at) at.push(p);
    else lanes.push([p]);
  }
  return lanes;
}

/** How far a part can go towards `by`, and what stops it there. */
export function partShift(seq: Sequence, part: Part, by: Frames): { by: Frames; stop?: Clip | Cue } {
  let [least, most]: [Frames, Frames] = [-part.start, Infinity];
  let before: Clip | Cue | undefined;
  let after: Clip | Cue | undefined;
  const beside = <T extends Clip | Cue>(mine: readonly T[], others: readonly T[], until: (o: T) => Frames) => {
    for (const m of mine)
      for (const o of others) {
        if (until(o) <= m.start) {
          if (until(o) - m.start > least) [least, before] = [until(o) - m.start, o];
        } else if (o.start - until(m) < most) [most, after] = [o.start - until(m), o];
      }
  };
  const inside = new Set([...part.clips, ...part.cues].map((o) => o.id));
  for (const trackId of new Set(part.clips.map((c) => c.trackId)))
    beside(
      part.clips.filter((c) => c.trackId === trackId),
      seq.clips.filter((c) => c.trackId === trackId && !inside.has(c.id)),
      end,
    );
  beside(part.cues, cuesOf(seq).filter((c) => !inside.has(c.id)), (c) => c.end);
  if (by > Math.max(0, most)) return { by: Math.max(0, most), ...(after ? { stop: after } : {}) };
  if (by < Math.min(0, least)) return { by: Math.min(0, least), ...(before ? { stop: before } : {}) };
  return { by };
}

/** Whether a group can lie `by` from where it is. Judged by where it comes to, as the engine does: it can pass over others. */
function fits(seq: Sequence, path: string, by: Frames): boolean {
  const split = <T extends { group?: string }>(all: readonly T[]) => [all.filter((o) => within(o.group, path)), all.filter((o) => !within(o.group, path))] as const;
  const free = <T extends Clip | Cue>(mine: readonly T[], others: readonly T[], until: (o: T) => Frames) => mine.every((m) => others.every((o) => until(o) <= m.start + by || o.start >= until(m) + by));
  const [clips, others] = split(seq.clips);
  const [cues, spoken] = split(cuesOf(seq));
  return [...clips, ...cues].every((o) => o.start + by >= 0) && clips.every((c) => free([c], others.filter((o) => o.trackId === c.trackId), end)) && free(cues, spoken, (c) => c.end);
}

/** The longest name the engine takes. */
const LONGEST = 64;
const taken = (seq: Sequence) => new Set([...seq.clips, ...cuesOf(seq), ...(seq.layers ?? [])].flatMap((o) => top(o.group) ?? []).concat((seq.layerGroups ?? []).map((g) => top(g.path)!)));
/** Why a part can't have this name, or null. */
export function nameProblem(seq: Sequence, name: string, was?: string): string | null {
  if (!name) return "A group needs a name.";
  if (name.includes("/")) return "A name can’t have a slash in it.";
  if (name.length > LONGEST) return `A name can be ${LONGEST} characters long. This is ${name.length}.`;
  if (name !== was && taken(seq).has(name)) return `There is a group “${name}” already.`;
  return null;
}
/** "Group 1", or the next that is free. */
export function freeName(seq: Sequence): string {
  const names = taken(seq);
  for (let n = 1; ; n++) if (!names.has(`Group ${n}`)) return `Group ${n}`;
}

export type PartOp =
  /** Puts these in the group `path`, made with them if there is none, or takes them out of theirs. */
  | { type: "group"; path: string | null; clipIds?: Id[]; cueIds?: Id[]; layerIds?: Id[] }
  /** Another name, or a place in another group; null takes it apart, and nothing moves. */
  | { type: "renameGroup"; path: string; to: string | null }
  | { type: "moveGroup"; path: string; delta: Frames }
  | { type: "groupState"; path: string; patch: { hidden?: boolean; locked?: boolean } }
  /** All that is in it goes with it. */
  | { type: "removeGroup"; path: string };

type Grouped = { group?: string };
function inGroup<T extends Grouped>(o: T, group: string | undefined): T {
  if (o.group === group) return o;
  const { group: _was, ...rest } = o;
  return (group === undefined ? rest : { ...rest, group }) as T;
}

/** The film with these clips, captions, text and graphics so much later, and the keys of the groups that go whole. */
export function shifted(seq: Sequence, goes: (o: { id: Id; group?: string }) => boolean, by: Frames): Sequence {
  let now = seq;
  const act = { do: "shift", by } as const;
  for (const b of groupsOf(seq.layers ?? [], seq.fps)) {
    const mine = b.layers.filter(goes);
    if (mine.length === b.layers.length) {
      const change = b.group === undefined ? null : groupChange(now, b.group, act);
      now = { ...now, layers: layersAfter(now, mine.map((l) => l.id), act, b.group), ...(change && change !== "nothing" && now.layerGroups ? { layerGroups: groupsAfter(now.layerGroups, b.group!, change) } : {}) };
    } else for (const l of mine) now = { ...now, layers: layersAfter(now, [l.id], act) };
  }
  const clips = seq.clips.map((c) => (goes(c) ? { ...c, start: c.start + by } : c));
  return { ...now, clips, ...(seq.captions ? { captions: { ...seq.captions, cues: seq.captions.cues.map((c) => (goes(c) ? { ...c, start: c.start + by, end: c.end + by } : c)).sort((a, b) => a.start - b.start) } } : {}) };
}

/** The film after one of these, as the engine does it. */
export function applyPartOp(seq: Sequence, op: PartOp): Sequence {
  const cues = seq.captions && ((f: (c: Cue) => Cue | null) => ({ captions: { ...seq.captions!, cues: seq.captions!.cues.flatMap((c) => f(c) ?? []) } }));
  switch (op.type) {
    case "group": {
      const to = op.path ?? undefined;
      const put = <T extends Grouped & { id: Id }>(ids: readonly Id[] | undefined, o: T) => (ids?.includes(o.id) ? inGroup(o, to) : o);
      return regrouped({ ...seq, clips: seq.clips.map((c) => put(op.clipIds, c)), ...cues?.((c) => put(op.cueIds, c)), ...(seq.layers ? { layers: seq.layers.map((l) => put(op.layerIds, l)) } : {}) });
    }
    case "renameGroup": {
      const outer = op.path.includes("/") ? op.path.slice(0, op.path.lastIndexOf("/")) : null;
      const now = (path: string | undefined) => (path !== undefined && within(path, op.path) ? [op.to ?? outer, path.slice(op.path.length + 1)].filter(Boolean).join("/") || undefined : path);
      const groups = seq.layerGroups?.flatMap((g) => (op.to === null && g.path === op.path ? [] : [{ ...g, path: now(g.path)! }]));
      return regrouped({ ...seq, clips: seq.clips.map((c) => inGroup(c, now(c.group))), ...cues?.((c) => inGroup(c, now(c.group))), ...(seq.layers ? { layers: seq.layers.map((l) => inGroup(l, now(l.group))) } : {}), ...(groups ? { layerGroups: groups } : {}) });
    }
    case "moveGroup": {
      if (!op.delta || !fits(seq, op.path, op.delta)) return seq;
      return shifted(seq, (o) => within(o.group, op.path), op.delta);
    }
    case "groupState": {
      const others = (seq.layerGroups ?? []).filter((g) => g.path !== op.path);
      const { hidden, locked, ...rest } = { ...(seq.layerGroups?.find((g) => g.path === op.path) ?? { path: op.path }), ...op.patch };
      return regrouped({ ...seq, layerGroups: [...others, { ...rest, ...(hidden ? { hidden: true as const } : {}), ...(locked ? { locked: true as const } : {}) }] });
    }
    case "removeGroup": {
      const stays = (o: Grouped) => !within(o.group, op.path);
      const groups = seq.layerGroups?.filter((g) => !within(g.path, op.path));
      return { ...seq, clips: seq.clips.filter(stays), ...cues?.((c) => (stays(c) ? c : null)), ...(seq.layers ? { layers: seq.layers.filter(stays) } : {}), ...(groups ? { layerGroups: groups } : {}) };
    }
  }
}

/** Layers know what they are hidden and locked with: worked out again. */
const regrouped = (seq: Sequence): Sequence => (seq.layers ? { ...seq, layers: withGroups(seq.layers, seq.layerGroups ?? []) } : seq);

/** Layers in a part are shown by what they are, not as one more bar with the part's name: `part` says so. */
export function markParts(seq: Sequence): Sequence {
  if (!seq.layers) return seq;
  const names = new Set([...seq.clips, ...cuesOf(seq)].flatMap((c) => top(c.group) ?? []));
  const now = (l: Layer) => (l.group !== undefined && names.has(top(l.group)!) ? top(l.group) : undefined);
  if (seq.layers.every((l) => l.part === now(l))) return seq;
  const layers = seq.layers.map((l) => {
    const part = now(l);
    if (l.part === part) return l;
    const { part: _was, ...rest } = l;
    return part === undefined ? rest : { ...rest, part };
  });
  return { ...seq, layers };
}
