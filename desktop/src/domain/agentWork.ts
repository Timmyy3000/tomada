import { sameWay, sourceSpan } from "./speed";
import { cuesOf, styleOf } from "./captions";
import { groupName, groupsOf, type Layer } from "./layers";
import { framesText } from "./time";
import type { Clip, Cue, Frames, Id, KeyTrack, MediaAsset, Sequence, Track } from "./types";

/*
 * What an agent's change did to the film, worked out from the film before and after it: which part of which piece is new
 * (the timeline lights up only that), where something was, and the same in words. Nothing here asks the engine.
 */

/** What lights up of a piece: all of it, or only what is named here. Frames from the piece's start; a group's keys are the film's. */
export interface Mark {
  parts?: [Frames, Frames][];
  keys?: Frames[];
  /** Only how loud it is. */
  level?: true;
}

/** What is no longer there: where a piece was, what was cut off it, or (`cut`) where it was cut. `of` is the piece it was. */
export interface Trace {
  of: Id;
  start: Frames;
  end: Frames;
  name?: string;
  cut?: true;
}

export interface Work {
  /** By clip, layer or caption; a group's own keys by `groupKey`. */
  marks: Map<string, Mark>;
  traces: Trace[];
  /** After the agent's name: "moved “Counter” 0.6 s later". */
  says: string;
  /** Everything it touched, also what only became shorter. */
  ids: string[];
  /** When each of those is. */
  spans?: ReadonlyMap<string, { start: Frames; end: Frames }>;
  /** Where in the film. Absent for what is nowhere in it, as its settings. */
  span?: [Frames, Frames];
}

export const groupKey = (path: string) => `group:${path}`;
const trackKey = (id: Id) => `track:${id}`;
/** What a track is called where a person sees it. */
export type TrackName = (track: Track, all: readonly Track[]) => string;

type Did = "added" | "took" | "cut" | "moved" | "trimmed" | "speed" | "keys" | "level" | "changed";
/** The order they are said in, the first being where the timeline goes. */
const ORDER: Did[] = ["added", "took", "cut", "moved", "trimmed", "speed", "level", "keys", "changed"];

interface Item {
  did: Did;
  /** How much later, longer or louder; how much a cut took out. */
  by?: number;
  start: Frames;
  end: Frames;
}
interface Span {
  start: Frames;
  end: Frames;
}

const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);
const clipSpan = (c: Clip): Span => ({ start: c.start, end: c.start + c.duration });

/** One thing on the timeline as a person counts them: a picture with its sound, a group or a line of words, a caption. */
interface Thing {
  name: string;
  noun: "clip" | "sound" | "text" | "graphic" | "caption" | "track";
  ids: Id[];
  /** What one of its parts is called. */
  part?: Map<Id, string>;
}

function thingsOf(seq: Sequence, media: readonly MediaAsset[], trackName: TrackName): Map<string, Thing> {
  const of = new Map<string, Thing>();
  const names = new Map(media.map((m) => [m.id, m.name]));
  const sounds = new Set(seq.tracks.filter((t) => t.ref.startsWith("A")).map((t) => t.id));
  const pairs = new Map<string, Thing>();
  for (const c of seq.clips) {
    const key = c.linkId ?? c.id;
    const thing = pairs.get(key) ?? { name: "", noun: "sound", ids: [] };
    pairs.set(key, thing);
    of.set(c.id, thing);
    thing.ids.push(c.id);
    if (!thing.name || !sounds.has(c.trackId)) thing.name = c.text ? c.text.words || "Title" : (names.get(c.assetId) ?? c.made?.asset.name ?? "a clip");
    if (!sounds.has(c.trackId)) thing.noun = c.text ? "text" : "clip";
  }
  for (const bar of groupsOf(seq.layers ?? [], seq.fps)) {
    const thing: Thing = {
      name: bar.label,
      noun: bar.layers.every((l) => l.kind === "text") ? "text" : "graphic",
      ids: bar.layers.map((l) => l.id),
      part: new Map(bar.layers.flatMap((l) => (l.words?.trim() ? [[l.id, l.words.trim()]] : []))),
    };
    for (const l of bar.layers) {
      of.set(l.id, thing);
      for (let path = l.group; path; path = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : undefined) {
        of.set(groupKey(path), thing);
        thing.part!.set(groupKey(path), groupName(path));
      }
    }
  }
  for (const t of seq.tracks) of.set(trackKey(t.id), { name: trackName(t, seq.tracks), noun: "track", ids: [trackKey(t.id)] });
  for (const c of cuesOf(seq)) of.set(c.id, { name: c.text, noun: "caption", ids: [c.id] });
  return of;
}

/** A piece somewhere else or of another length: what of it is new, and what it left. */
function retimed(id: Id, a: Span, b: Span, work: Work): Item {
  const longer = b.end - b.start - (a.end - a.start);
  const edge = longer === 0 ? null : a.end === b.end ? "start" : a.start === b.start ? "end" : null;
  if (!edge) {
    work.marks.set(id, {});
    work.traces.push({ of: id, ...a });
    return longer ? { did: "changed", ...b } : { did: "moved", by: b.start - a.start, ...b };
  }
  if (longer > 0) work.marks.set(id, { parts: [edge === "start" ? [0, longer] : [b.end - b.start - longer, b.end - b.start]] });
  else work.traces.push(edge === "start" ? { of: id, start: a.start, end: b.start } : { of: id, start: b.end, end: a.end });
  return { did: "trimmed", by: longer, ...b };
}

/** When the keys are that are new or not as they were; with none, those that are gone. */
function newKeys(was: readonly KeyTrack[] = [], is: readonly KeyTrack[] = []): Frames[] {
  const all = (tracks: readonly KeyTrack[]) => new Map(tracks.flatMap(({ keys, ...of }) => (keys as { at: Frames }[]).map((k) => [JSON.stringify([of, k]), k.at] as const)));
  const [old, now] = [all(was), all(is)];
  const not = (a: Map<string, Frames>, b: Map<string, Frames>) => [...new Set([...a].filter(([k]) => !b.has(k)).map(([, at]) => at))];
  const fresh = not(now, old);
  return fresh.length ? fresh : not(old, now);
}

/** What of a clip is louder or quieter, and by how much when that is one number. */
function newLevel(a: Clip, b: Clip, fps: number): { mark: Mark; by?: number } {
  const whole = (b.levels?.gainDb ?? 0) - (a.levels?.gainDb ?? 0) || (b.sound?.volumeDb ?? 0) - (a.sound?.volumeDb ?? 0);
  if (!same(a.levels?.keys ?? [], b.levels?.keys ?? [])) return { mark: { level: true } };
  if (whole) return { mark: { level: true }, by: whole };
  const [was, is] = [a.levels?.gains ?? [], b.levels?.gains ?? []];
  const fresh = is.filter((g) => !was.some((h) => same(g, h)));
  const gone = was.filter((g) => !is.some((h) => same(g, h)));
  const spans = [...fresh, ...gone].map((g): [Frames, Frames] => [g.offset * fps, (g.offset + g.duration) * fps]);
  if (!spans.length) {
    // Its fades, at its ends.
    const fade = (side: "fadeIn" | "fadeOut") => ((a.levels?.[side] ?? 0) === (b.levels?.[side] ?? 0) ? 0 : Math.max(a.levels?.[side] ?? 0, b.levels?.[side] ?? 0) * fps);
    const [lead, tail] = [fade("fadeIn"), fade("fadeOut")];
    if (lead) spans.push([0, lead]);
    if (tail) spans.push([b.duration - tail, b.duration]);
    return { mark: { level: true, ...(spans.length ? { parts: spans } : {}) } };
  }
  const by = fresh.length + gone.length === 1 || (fresh.length === 1 && gone.length === 1) ? (fresh[0]?.gainDb ?? 0) - (gone[0]?.gainDb ?? 0) : 0;
  return { mark: { level: true, parts: merged(spans) }, ...(by ? { by } : {}) };
}

/** Stretches of time that touch as one. */
export function merged(spans: readonly [Frames, Frames][]): [Frames, Frames][] {
  const out: [Frames, Frames][] = [];
  for (const [a, b] of [...spans].sort((x, y) => x[0] - y[0])) {
    const last = out.at(-1);
    if (last && a <= last[1] + 1) last[1] = Math.max(last[1], b);
    else out.push([a, b]);
  }
  return out;
}

/** The marks of two changes to one piece as one: all of it when either was, or when they were of different kinds. */
export function joined(a: Mark | undefined, b: Mark): Mark {
  if (!a) return b;
  if (a.keys && b.keys) return { keys: [...new Set([...a.keys, ...b.keys])] };
  if (a.keys || b.keys || a.level !== b.level) return {};
  // Without parts it is all of the piece, or all of its sound.
  return { ...(a.level ? { level: true } : {}), ...(a.parts && b.parts ? { parts: merged([...a.parts, ...b.parts].map(([x, y]) => [x, y])) } : {}) };
}

function clipsChanged(from: Sequence, to: Sequence, work: Work, items: Map<string, Item>): void {
  const was = new Map(from.clips.map((c) => [c.id, c]));
  const is = new Map(to.clips.map((c) => [c.id, c]));
  const ends = sourceSpan;
  /** A clip cut in pieces keeps its id on one of them: the others are of its file, from what it no longer shows. */
  const pieces = new Map<Id, Clip[]>();
  for (const c of to.clips) {
    if (was.has(c.id)) continue;
    const [a, b] = ends(c);
    const whole = !c.assetId || c.still ? undefined : from.clips.find((w) => {
      const kept = is.get(w.id);
      if (w.assetId !== c.assetId || w.trackId !== c.trackId || !kept || kept.duration >= w.duration) return false;
      const [[w0, w1], [k0, k1]] = [ends(w), ends(kept)];
      // Inside a ramp places are worked out, and two parts of one cut meet but for the last digits.
      const off = c.ramps || w.ramps || kept.ramps ? 1e-6 : 0;
      return a >= w0 - off && b <= w1 + off && (a >= k1 - off || b <= k0 + off);
    });
    if (whole) pieces.set(whole.id, [...(pieces.get(whole.id) ?? []), c]);
    else {
      work.marks.set(c.id, {});
      items.set(c.id, { did: "added", ...clipSpan(c) });
    }
  }
  for (const c of to.clips) {
    const old = was.get(c.id);
    if (!old || old === c) continue;
    const cut = pieces.get(c.id);
    if (cut) {
      const all = [c, ...cut].sort((a, b) => a.start - b.start);
      for (const [i, p] of all.entries()) if (i) work.traces.push({ of: c.id, start: p.start, end: p.start, cut: true });
      items.set(c.id, { did: "cut", by: old.duration - all.reduce((sum, p) => sum + p.duration, 0), start: all[1]!.start, end: all[1]!.start });
      continue;
    }
    if (!sameWay(old, c)) {
      work.marks.set(c.id, {});
      items.set(c.id, { did: "speed", ...clipSpan(c) });
      continue;
    }
    if (old.start !== c.start || old.duration !== c.duration || old.trackId !== c.trackId) {
      items.set(c.id, retimed(c.id, clipSpan(old), clipSpan(c), work));
      // On the same track it lies over where it was: only what it left bare is outlined.
      const was = work.traces.at(-1);
      if (was?.of === c.id && old.trackId === c.trackId) {
        if (c.start > old.start) was.end = Math.min(was.end, c.start);
        else if (c.start < old.start) was.start = Math.max(was.start, c.start + c.duration);
        // It covers all of it.
        if (was.end <= was.start) work.traces.pop();
      }
      continue;
    }
    // A link to its sound can be made anew without anything being different.
    const { keyframes: k0, levels: l0, sound: s0, linkId: _a, group: _in, tied: _t, ...a } = old;
    const { keyframes: k1, levels: l1, sound: s1, linkId: _b, group: _now, tied: _u, ...b } = c;
    if (!same(a, b)) {
      work.marks.set(c.id, {});
      items.set(c.id, { did: "changed", ...clipSpan(c) });
    } else if (!same(k0, k1)) {
      work.marks.set(c.id, { keys: newKeys(k0, k1) });
      items.set(c.id, { did: "keys", ...clipSpan(c) });
    } else if (!same(l0, l1) || !same(s0, s1)) {
      const { mark, by } = newLevel(old, c, to.fps);
      work.marks.set(c.id, mark);
      const [first, last] = [mark.parts?.[0]?.[0] ?? 0, mark.parts?.at(-1)?.[1] ?? c.duration];
      items.set(c.id, { did: "level", ...(by === undefined ? {} : { by }), start: c.start + Math.round(first), end: c.start + Math.round(last) });
    }
  }
  for (const c of from.clips) if (!is.has(c.id)) items.set(c.id, { did: "took", ...clipSpan(c) });
}

function layersChanged(from: Sequence, to: Sequence, work: Work, items: Map<string, Item>): void {
  const was = new Map((from.layers ?? []).map((l) => [l.id, l]));
  const is = new Map((to.layers ?? []).map((l) => [l.id, l]));
  for (const l of to.layers ?? []) {
    const old = was.get(l.id);
    if (old === l) continue;
    if (!old) {
      work.marks.set(l.id, {});
      items.set(l.id, { did: "added", start: l.start, end: l.end });
      continue;
    }
    // One without an end is there to the film's: that it ends later is the film's doing.
    const end = old.open && l.open ? l.end : old.end;
    if (old.start !== l.start || end !== l.end) {
      items.set(l.id, retimed(l.id, { start: old.start, end }, { start: l.start, end: l.end }, work));
      continue;
    }
    // What its groups do to it is said of them.
    const split = ({ keys, path, moves, animation, arrives, color, colors, held: _h, carried: _c, start: _s, end: _e, startsOn: _o, endsOn: _n, tied: _t, graph: _g, graphFrom: _f, ...rest }: Layer) => ({ rest: { ...rest, color: old.colors || l.colors ? undefined : color }, motion: [keys, path, l.open ? undefined : moves, animation, arrives, colors] });
    const [a, b] = [split(old), split(l)];
    const whole = !same(a.rest, b.rest);
    if (!whole && same(a.motion, b.motion)) continue;
    const mark = whole ? {} : motionMark(old, l);
    work.marks.set(l.id, mark);
    items.set(l.id, { did: whole ? "changed" : "keys", start: l.start, end: l.end });
  }
  for (const l of from.layers ?? []) if (!is.has(l.id)) items.set(l.id, { did: "took", start: l.start, end: l.end });
  const groups = (seq: Sequence) => new Map((seq.layerGroups ?? []).map((g) => [g.path, g.keyframes]));
  const [g0, g1] = [groups(from), groups(to)];
  for (const path of new Set([...g0.keys(), ...g1.keys()])) {
    if (same(g0.get(path), g1.get(path))) continue;
    const inside = (to.layers ?? []).filter((l) => l.group === path || l.group?.startsWith(`${path}/`));
    if (!inside.length) continue;
    work.marks.set(groupKey(path), { keys: newKeys(g0.get(path), g1.get(path)) });
    items.set(groupKey(path), { did: "keys", start: Math.min(...inside.map((l) => l.start)), end: Math.max(...inside.map((l) => l.end)) });
  }
}

/** A track made louder or quieter: all that is heard of it. */
function tracksChanged(from: Sequence, to: Sequence, work: Work, items: Map<string, Item>): void {
  const was = new Map(from.tracks.map((t) => [t.id, t.gainDb ?? 0]));
  for (const t of to.tracks) {
    const by = (t.gainDb ?? 0) - (was.get(t.id) ?? t.gainDb ?? 0);
    const on = by ? to.clips.filter((c) => c.trackId === t.id) : [];
    if (!on.length) continue;
    for (const c of on) work.marks.set(c.id, joined(work.marks.get(c.id), { level: true }));
    items.set(trackKey(t.id), { did: "level", by, start: Math.min(...on.map((c) => c.start)), end: Math.max(...on.map((c) => c.start + c.duration)) });
  }
}

/** When a layer moves anew. Only the times of its keys are known here: with those as they were, all of them. */
function motionMark(old: Layer, l: Layer): Mark {
  // Words that arrive at another time.
  const words = l.arrives?.filter((t, i) => t !== old.arrives?.[i]);
  if (words?.length && words.length < (l.arrives?.length ?? 0)) return { keys: [...new Set(words)] };
  if (!same(old.arrives, l.arrives)) return {};
  const times = (x: Layer) => Object.values(x.keys ?? {}).flat();
  const before = new Set(times(old));
  const all = times(l).length ? times(l) : (l.moves ?? []).map(([a]) => Math.round(a));
  const fresh = all.filter((at) => !before.has(at));
  const keys = [...new Set(fresh.length ? fresh : all)].map((at) => at - l.start).filter((at) => at >= 0 && at <= l.end - l.start);
  return keys.length ? { keys } : {};
}

/** A caption as it is seen: when its words are said shows only with a look that follows them. */
function shownOf({ captions }: Sequence, { words, ...cue }: Cue): Cue {
  const look = captions && styleOf(captions, cue).look;
  return look && look !== "none" && words ? { ...cue, words } : cue;
}

/** What `now` has that `from` hasn't. Null when nothing a person would see is different. */
export function workOf(from: Sequence, now: Sequence, media: readonly MediaAsset[], trackName: TrackName = (t) => t.ref): Work | null {
  if (from === now) return null;
  const work: Work = { marks: new Map(), traces: [], says: "", ids: [] };
  const items = new Map<string, Item>();
  clipsChanged(from, now, work, items);
  layersChanged(from, now, work, items);
  tracksChanged(from, now, work, items);
  const [cues, had] = [new Map(cuesOf(now).map((c) => [c.id, c])), new Map(cuesOf(from).map((c) => [c.id, c]))];
  for (const c of cues.values()) {
    const old = had.get(c.id);
    if (old && same(shownOf(from, old), shownOf(now, c))) continue;
    if (old && (old.start !== c.start || old.end !== c.end)) items.set(c.id, retimed(c.id, { start: old.start, end: old.end }, { start: c.start, end: c.end }, work));
    else {
      work.marks.set(c.id, {});
      items.set(c.id, { did: old ? "changed" : "added", start: c.start, end: c.end });
    }
  }
  for (const c of had.values()) if (!cues.has(c.id)) items.set(c.id, { did: "took", start: c.start, end: c.end });

  if (!items.size) {
    const says = settings(from, now);
    return says ? { ...work, says } : null;
  }
  // A track's clips light up for it, and are where it is.
  work.ids = [...new Set([...items.keys(), ...work.marks.keys()])];
  const clips = new Map(now.clips.map((c) => [c.id, clipSpan(c)]));
  work.spans = new Map(work.ids.flatMap((id) => (items.get(id) ?? clips.get(id) ? [[id, (items.get(id) ?? clips.get(id))!]] : [])));
  const [before, after] = [thingsOf(from, media, trackName), thingsOf(now, media, trackName)];
  // Its name stays with what was taken out: nothing else says what it was.
  for (const [id, item] of items) if (item.did === "took") work.traces.push({ of: id, start: item.start, end: item.end, name: before.get(id)!.part?.get(id) ?? before.get(id)!.name });
  const said = summed(items, before, after);
  work.says = inWords(said, now.fps);
  const first = said.filter((s) => s.did === ORDER.find((d) => said.some((x) => x.did === d))).sort((a, b) => a.start - b.start)[0]!;
  work.span = [first.start, first.end];
  return work;
}

/** Something that isn't on the timeline as a piece. */
function settings(from: Sequence, now: Sequence): string | null {
  if (!same(from.transitions ?? [], now.transitions ?? [])) {
    const more = (now.transitions?.length ?? 0) - (from.transitions?.length ?? 0);
    return more > 0 ? (more === 1 ? "added a transition" : `added ${more} transitions`) : more < 0 ? "took out a transition" : "changed a transition";
  }
  if (!same(from.tracks, now.tracks)) return onTracks(from, now) ?? "changed the tracks";
  const louder = (now.masterGainDb ?? 0) - (from.masterGainDb ?? 0);
  if (louder) return `made the whole film ${loudness(louder)}`;
  const rest = ({ clips: _c, layers: _l, layerGroups: _g, graphicsEnd: _e, pictureEnd: _p, moments: _m, ...r }: Sequence) => (r.captions ? { ...r, captions: { ...r.captions, cues: r.captions.cues.map(({ words: _w, ...c }) => c) } } : r);
  if (!same(rest(from), rest(now))) return "changed the film’s settings";
  const [was, is] = [from.moments ?? [], now.moments ?? []];
  if (same(was, is)) return null;
  const more = is.filter((m) => !was.some((w) => w.id === m.id)).length;
  return more ? (more === 1 ? "named a moment" : `named ${more} moments`) : is.length < was.length ? "took out a moment’s name" : "moved a moment";
}

const SWITCHES = { muted: ["muted", "unmuted"], soloed: ["soloed", "stopped soloing"], hidden: ["hid", "showed"], locked: ["locked", "unlocked"] } as const;
/** One switch of one track, in words. */
function onTracks(from: Sequence, now: Sequence): string | null {
  if (now.tracks.length > from.tracks.length) return now.tracks.length === from.tracks.length + 1 ? "added a track" : `added ${now.tracks.length - from.tracks.length} tracks`;
  if (now.tracks.length < from.tracks.length) return "took out a track";
  const other = now.tracks.flatMap((t, i) => (same(t, from.tracks[i]) ? [] : [[from.tracks[i]!, t] as const]));
  if (other.length !== 1) return null;
  const [was, is] = other[0]!;
  const key = (Object.keys(SWITCHES) as (keyof typeof SWITCHES)[]).find((k) => was[k] !== is[k]);
  return key && same({ ...was, [key]: is[key] }, is) ? `${SWITCHES[key][is[key] ? 0 : 1]} ${is.ref}` : null;
}
const loudness = (by: number) => `${Math.round(Math.abs(by) * 10) / 10} dB ${by > 0 ? "louder" : "quieter"}`;

/** What was done to one thing. */
interface Said extends Item {
  /** Absent for several parts of one thing. */
  name?: string;
  /** The thing it is a part of. */
  within?: string;
  /** How many parts of it. */
  parts: number;
  noun: Thing["noun"];
}

function summed(items: ReadonlyMap<string, Item>, before: Map<string, Thing>, after: Map<string, Thing>): Said[] {
  const by = new Map<Thing, [string, Item][]>();
  for (const [id, item] of items) {
    const thing = (item.did === "took" ? before : after).get(id)!;
    // Part of a thing that is still there: said of that, as it is now.
    const now = item.did === "took" ? thing.ids.map((x) => after.get(x)).find((t) => t) : undefined;
    const key = now ?? thing;
    by.set(key, [...(by.get(key) ?? []), [id, item]]);
  }
  const out: Said[] = [];
  for (const [thing, all] of by) {
    // Its own keys go along when all of it does.
    const parts = all.filter(([id]) => !id.startsWith("group:"));
    const of = parts.length && !parts.every(([, i]) => i.did === "keys") ? parts : all;
    const one = of[0]![1];
    // Something of it is still there.
    const left = one.did === "took" && after.get(thing.ids[0]!) === thing;
    const whole = !left && (of.length >= thing.ids.length || of.some(([id]) => id.startsWith("group:")));
    const span = { start: Math.min(...of.map(([, i]) => i.start)), end: Math.max(...of.map(([, i]) => i.end)) };
    const base = { ...span, noun: thing.noun, parts: of.length };
    const alike = of.every(([, i]) => i.did === one.did && i.by === one.by);
    // A picture with its sound is one thing: what happened to the sound alone is said of both, but not that it came or went.
    const pair = !thing.part && one.did !== "added" && one.did !== "took";
    if (alike && (whole || pair)) {
      const keys = of.length === 1 ? thing.part?.get(of[0]![0]) : undefined;
      out.push({ ...one, ...base, name: one.did === "keys" && keys ? keys : thing.name });
    } else if (alike && thing.part && of.length === 1) {
      const name = (one.did === "took" ? before.get(of[0]![0])! : thing).part?.get(of[0]![0]);
      out.push({ ...one, ...base, ...(name ? { name } : {}), ...(one.did === "added" || one.did === "took" ? { within: thing.name } : name ? {} : { name: thing.name }) });
    } else if (alike && thing.part && (one.did === "added" || one.did === "took")) out.push({ ...one, ...base, within: thing.name });
    else out.push({ did: "changed", ...base, name: thing.name });
  }
  // Taken out and put back anew under the same name: that is a change to it.
  return out.flatMap((s) => {
    const twin = (did: Did) => s.name && !s.within && out.some((o) => o.did === did && !o.within && o.name === s.name && o.noun === s.noun);
    if (s.did === "took" && twin("added")) return [];
    return [s.did === "added" && twin("took") ? { ...s, did: "changed" as const } : s];
  });
}

const LONGEST = 40;
const q = (name: string) => `“${name.length > LONGEST ? `${name.slice(0, LONGEST - 1).trimEnd()}…` : name}”`;
const NOUNS: Record<Thing["noun"], string> = { clip: "clips", sound: "sounds", text: "texts", graphic: "graphics", caption: "captions", track: "tracks" };

function inWords(said: readonly Said[], fps: number): string {
  const many = (of: readonly Said[]) => `${of.length} ${of.every((s) => s.noun === of[0]!.noun) ? NOUNS[of[0]!.noun] : "pieces"}`;
  const time = (by: Frames) => {
    const [n, s] = [Math.abs(by), Math.round((Math.abs(by) / fps) * 10) / 10];
    return s < 0.1 || n < 3 ? framesText(n) : `${s} s`;
  };
  const later = (by: Frames) => (by ? `${time(by)} ${by > 0 ? "later" : "sooner"}` : "to another track");
  const longer = (by: Frames) => `${time(by)} ${by > 0 ? "longer" : "shorter"}`;
  const phrase = (did: Did, of: readonly Said[]): string => {
    const one = of.length === 1 ? of[0]! : undefined;
    const what = one ? (one.name ? q(one.name) : one.parts === 1 ? "a piece" : `${one.parts} pieces`) : many(of);
    const by = of.every((s) => s.by === of[0]!.by) ? of[0]!.by : undefined;
    switch (did) {
      case "added":
        return `added ${what}${one?.within ? ` to ${q(one.within)}` : ""}`;
      case "took":
        return one?.within ? `took ${what} out of ${q(one.within)}` : `took out ${what}`;
      case "cut":
        return one ? (one.by && one.by > 0 ? `cut ${time(one.by)} out of ${what}` : `cut ${what} in two`) : `cut ${what}`;
      case "moved":
        return `moved ${what}${by === undefined ? "" : ` ${later(by)}`}`;
      case "trimmed":
        if (of.length === 2 && of.every((s) => s.name)) return `made ${of.map((s) => `${q(s.name!)} ${longer(s.by!)}`).join(", ")}`;
        return by === undefined ? `changed how long ${what} are` : `made ${what} ${longer(by)}`;
      case "level": {
        if (!by) return `changed how loud ${what} ${one ? "is" : "are"}`;
        return `made ${what} ${loudness(by)}`;
      }
      case "speed":
        return `changed how fast ${what} ${one ? "goes" : "go"}`;
      case "keys":
        return `changed how ${what} ${one ? "moves" : "move"}`;
      case "changed":
        return `changed ${what}`;
    }
  };
  const dids = ORDER.filter((d) => said.some((s) => s.did === d));
  if (dids.length > 2) return phrase("changed", said);
  return dids.map((d) => phrase(d, said.filter((s) => s.did === d))).join(", ");
}
