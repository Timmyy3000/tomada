import { cuesOf } from "./captions";
import { heldBy, within, type Layer } from "./layers";
import { shifted } from "./parts";
import type { Clip, Cue, Frames, Id, Ramp, Sequence } from "./types";

/*
 * How fast a clip goes through its file (docs/speed.md). One rule gives every place in it: where it starts, and the time
 * into the clip times its speed. Without a speed it goes as filmed; at 0 it holds one frame; below 0 it goes back.
 * One with ramps changes its speed on the way: it goes forwards all through, and its ramps say where it is, not where it
 * starts. The engine works the same out to the nearest 1/705600000 s inside a ramp; what is lost here is far less than that.
 */

/** In percent, as the engine takes them. */
export const SPEEDS = { least: 1, most: 10000 };

export const holds = (c: Clip) => c.speed === 0;
export const backwards = (c: Clip) => (c.speed ?? 1) < 0;
/** Exactly as filmed, all through. */
export const asFilmed = (c: Clip) => c.speed === undefined && !c.ramps;

type Way = Pick<Clip, "sourceIn" | "speed" | "ramps">;
/** The last ramp it has come to, or the first where it has come to none, and how fast it went before that. */
function rampAt(c: Way, come: (r: Ramp) => boolean): { ramp: Ramp; before: number } {
  const ramps = c.ramps!;
  let i = 0;
  while (i + 1 < ramps.length && come(ramps[i + 1]!)) i++;
  return { ramp: ramps[i]!, before: i ? ramps[i - 1]!.to : (c.speed ?? 1) };
}
/** How much of its file a ramp has played `x` of the way through it: its speed goes along 3x² - 2x³, level at both ends. */
const through = (r: Ramp, before: number, x: number) => r.duration * (before * x + (r.to - before) * (x ** 3 - x ** 4 / 2));

/** Where in its file it is, `into` frames after its start. */
export function sourceAt(c: Way, into: number): number {
  if (!c.ramps) return c.sourceIn + into * (c.speed ?? 1);
  const { ramp, before } = rampAt(c, (r) => r.at <= into);
  const since = into - ramp.at;
  if (since <= 0) return ramp.from + since * before;
  const past = since - ramp.duration;
  return past >= 0 ? ramp.from + through(ramp, before, 1) + past * ramp.to : ramp.from + through(ramp, before, since / ramp.duration);
}
/** The other way round, of one with ramps: how many frames after its start it comes to that place in its file. */
function comesTo(c: Way, at: number): number {
  const { ramp, before } = rampAt(c, (r) => r.from <= at);
  const more = at - ramp.from;
  if (more <= 0) return ramp.at + more / before;
  const past = more - through(ramp, before, 1);
  if (past >= 0) return ramp.at + ramp.duration + past / ramp.to;
  let [low, high] = [0, 1];
  for (let i = 0; i < 50; i++) {
    const x = (low + high) / 2;
    if (through(ramp, before, x) <= more) low = x;
    else high = x;
  }
  return ramp.at + low * ramp.duration;
}

/** The slowest and the fastest it goes between its ends. */
export function speeds(c: Clip): [number, number] {
  if (!c.ramps) return [c.speed ?? 1, c.speed ?? 1];
  const all = c.ramps.flatMap((r, i) => {
    const before = i ? c.ramps![i - 1]!.to : (c.speed ?? 1);
    // Partly in it counts as both: its speed goes only up or only down over a ramp.
    const inside = r.at < c.duration && r.at + r.duration > 0;
    const goesOn = r.at < c.duration && (c.ramps![i + 1]?.at ?? Infinity) > 0;
    return [...((i === 0 && r.at > 0) || inside ? [before] : []), ...(goesOn ? [r.to] : [])];
  });
  return [Math.min(...all), Math.max(...all)];
}
/** Whether its speed changes on the way: then no one number is its speed. A part cut beside every ramp goes evenly. */
export const varies = (c: Clip) => !!c.ramps && speeds(c)[0] !== speeds(c)[1];
/** Its ramps as they are for the part of it that begins `by` frames after its start. */
const rampsFrom = (c: Way, by: Frames) => (c.ramps ? { ramps: c.ramps.map((r) => ({ ...r, at: r.at - by })) } : {});
/** What it plays from `by` frames after its start on. */
export const goingOn = (c: Way, by: Frames) => ({ sourceIn: sourceAt(c, by), ...rampsFrom(c, by) });
/** Whether two go through their file in the same way, wherever each begins and ends. */
export function sameWay(a: Way, b: Way): boolean {
  if (a.speed !== b.speed || a.ramps?.length !== b.ramps?.length) return false;
  const near = (x: number, y: number) => Math.abs(x - y) < 1e-6;
  const [p, q] = [a.ramps ?? [], b.ramps ?? []];
  return p.every((r, i) => near(r.at - p[0]!.at, q[i]!.at - q[0]!.at) && near(r.from, q[i]!.from) && near(r.duration, q[i]!.duration) && r.to === q[i]!.to);
}

/** How much of its file it plays. */
export const played = (c: Clip) => (c.ramps ? sourceAt(c, c.duration) - sourceAt(c, 0) : c.duration * pace(c));
/** How fast, whichever way; 1 for a held frame, by which nothing is divided. Where it changes, how fast on average. */
export const pace = (c: Clip): number => (varies(c) ? played(c) / c.duration : Math.abs(speeds(c)[0] || 1));
/** The stretch of its file, from the earliest to the latest. */
export function sourceSpan(c: Clip): [Frames, Frames] {
  if (holds(c)) return [c.sourceIn, c.sourceIn + 1];
  if (c.ramps) return [sourceAt(c, 0), sourceAt(c, c.duration)];
  const end = sourceAt(c, c.duration);
  return c.sourceIn <= end ? [c.sourceIn, end] : [end, c.sourceIn];
}

/** How much longer it can get at each end before its file ends. An image and a held frame go on for as long as is wanted. */
export function room(c: Clip, asset: Frames): { start: Frames; end: Frames } {
  if (c.still || holds(c)) return { start: Infinity, end: Infinity };
  if (c.ramps) return { start: Math.max(0, Math.floor(1e-6 - comesTo(c, 0))), end: Math.max(0, Math.floor(comesTo(c, asset) - c.duration + 1e-6)) };
  const [from, to] = sourceSpan(c);
  const [before, after] = [from, asset - to].map((f) => Math.floor(f / pace(c) + 1e-6)) as [Frames, Frames];
  return backwards(c) ? { start: after, end: before } : { start: before, end: after };
}

/** Its speed in percent. Clips last whole frames, so 80% of a short one is a little off: it reads as the roundest that gives this length. */
export function percent(c: Clip): number {
  const exact = pace(c) * 100;
  for (const step of [100, 50, 10, 5, 1]) {
    const round = Math.round(exact / step) * step;
    if (round > 0 && lasting(c, round) === c.duration) return round;
  }
  return Math.round(exact * 10) / 10;
}
/** The shortest and the longest it can last. */
export const lengths = (c: Clip) => ({ least: Math.max(1, Math.ceil((played(c) * 100) / SPEEDS.most - 1e-6)), most: Math.floor((played(c) * 100) / SPEEDS.least + 1e-6) });
/** How long it would last at so many percent. */
export function lasting(c: Clip, percent: number): Frames {
  const { least, most } = lengths(c);
  return Math.min(most, Math.max(least, Math.round((played(c) * 100) / percent)));
}
/** The next whole percent, up or down, at which it lasts another number of frames. */
export function nextPercent(c: Clip, from: number, by: 1 | -1, least: number, most: number): number {
  const now = lasting(c, from);
  for (let p = by > 0 ? Math.floor(from) + 1 : Math.ceil(from) - 1; p >= least && p <= most; p += by) if (lasting(c, p) !== now) return p;
  return from;
}

/** "25% to 100%" of one that changes its speed: the slowest and the fastest. */
export function speedRange(c: Clip, to = "% to "): string {
  const [least, most] = speeds(c).map((s) => Math.round(s * 1000) / 10);
  return `${least}${to}${most}%`;
}
/** "80%, backwards", as a section's state and aloud. Null when it goes as filmed. */
export function speedWords(c: Clip): string | null {
  if (asFilmed(c)) return null;
  if (holds(c)) return "Held frame";
  if (varies(c)) return speedRange(c);
  if (percent(c) !== 100) return `${percent(c)}%${backwards(c) ? ", backwards" : ""}`;
  // So near to as filmed that its length is the same.
  return backwards(c) ? "Backwards" : null;
}

export type SpeedOp = { type: "speed"; clipId: Id; duration: Frames; backwards: boolean; push: boolean };
export type HoldOp = { type: "hold"; clipId: Id; at: Frames; duration: Frames };

const end = (c: Clip) => c.start + c.duration;
/** It and what it is linked with. */
export const groupOf = (seq: Sequence, c: Clip) => (c.linkId === undefined ? [c] : [c, ...seq.clips.filter((o) => o.linkId === c.linkId && o.id !== c.id)]);
/** Where the last of them on a track ends. */
const lastEnd = (clips: readonly Clip[], trackId: Id) => Math.max(...clips.filter((c) => c.trackId === trackId).map(end));
/** What goes along when a clip lasts longer or shorter, all by one time (docs/speed.md of the engine, "With groups"). */
export interface Later {
  clips: Clip[];
  cues: Cue[];
  layers: Layer[];
  /** The groups that go whole; what is in them is in the lists above too. */
  groups: string[];
}
export const anyLater = (l: Later) => l.clips.length + l.cues.length + l.layers.length > 0;

/** The picture among linked clips: a cut is one of the picture. */
const pictureOf = (seq: Sequence, group: readonly Clip[]) => group.find((c) => seq.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V")) ?? group[0]!;

/**
 * What comes after `group`, a clip and those it is linked with: on their tracks (at `from` or later), with all that is
 * linked with, wherever it begins, so a sound that begins before its picture still does. A clip in another group takes
 * that whole group along. Of the clip's own group goes what begins then or later, on any track, text and captions too;
 * and with captions of it all later captions. When a group that goes whole has captions, so does every caption that begins
 * with the first of them or later, in a group or in none; one in a group takes that whole group along, until nothing more joins.
 */
export function laterThan(seq: Sequence, group: readonly Clip[], from?: Frames, tracks = group.map((g) => g.trackId)): Later {
  const own = group[0]!.group;
  const since = from ?? end(pictureOf(seq, group));
  const mine = new Set(group.map((g) => g.id));
  const others = seq.clips.filter((c) => !mine.has(c.id));
  const inside = (o: { group?: string; start: Frames }) => own !== undefined && within(o.group, own) && o.start >= since;
  const on = others.filter((c) => inside(c) || (tracks.includes(c.trackId) && c.start >= (from ?? lastEnd(group, c.trackId))));
  const links = new Set(on.flatMap((c) => c.linkId ?? []));
  const clips = others.filter((c) => on.includes(c) || (c.linkId !== undefined && links.has(c.linkId)));
  const cues = cuesOf(seq).some(inside) ? cuesOf(seq).filter((c) => c.start >= since) : [];
  const layers = (seq.layers ?? []).filter(inside);
  /** The outermost group around something that the changed clip isn't in. */
  const whole = ({ group: path }: { group?: string }) => path?.split("/").map((_, i, names) => names.slice(0, i + 1).join("/")).find((p) => !within(own, p));
  const goes = <T extends { id: Id; group?: string }>(all: readonly T[], some: readonly T[], groups: readonly string[]) => all.filter((o) => some.includes(o) || groups.some((g) => within(o.group, g)));
  const join = (spoken: readonly Cue[], known: number): Later => {
    const groups = [...new Set([...clips, ...spoken, ...layers].flatMap((o) => whole(o) ?? []))].sort();
    if (groups.length === known) return { clips: goes(others, clips, groups), cues: goes(cuesOf(seq), spoken, groups), layers: goes(seq.layers ?? [], layers, groups), groups };
    const first = Math.min(...goes(cuesOf(seq), [], groups).map((c) => c.start));
    // Of the clip's own group only what begins later goes.
    return join(cuesOf(seq).filter((c) => spoken.includes(c) || (c.start >= first && !(own !== undefined && within(c.group, own)))), groups.length);
  };
  return join(cues, 0);
}
/** What waits behind a held frame: on its own track, and on those of the sound of the clip it was cut from. */
export function behindHold(seq: Sequence, hold: Clip): Later {
  const beside = seq.clips.filter((c) => c.trackId === hold.trackId && c.assetId === hold.assetId && (end(c) === hold.start || c.start === end(hold)));
  return laterThan(seq, [hold], end(hold), [hold.trackId, ...beside.flatMap((c) => groupOf(seq, c).map((p) => p.trackId))]);
}
/** How far later clips go when `group` is `made`: as the end of the picture does, or further where a sound that is longer needs it. */
function needed(seq: Sequence, group: readonly Clip[], made: readonly Clip[]): Frames {
  const shown = pictureOf(seq, group);
  let by = end(made.find((c) => c.id === shown.id)!) - end(shown);
  for (const o of seq.clips) if (!group.some((g) => g.id === o.id) && group.some((g) => g.trackId === o.trackId) && o.start >= lastEnd(group, o.trackId)) by = Math.max(by, lastEnd(made, o.trackId) - o.start);
  return by;
}
/** What to say when a caption that stays is where one that goes along would come to. Null when none is. */
export function captionInWay(seq: Sequence, later: Later, by: Frames): string | null {
  const stays = cuesOf(seq).filter((c) => !later.cues.includes(c));
  const inWay = by && stays.find((c) => later.cues.some((l) => c.start < l.end + by && l.start + by < c.end));
  if (!inWay) return null;
  const words = inWay.text.replace(/\s+/g, " ").trim();
  return `The caption “${words.length > 40 ? `${words.slice(0, 39).trimEnd()}…` : words}” stays, and a later one would land on it. Move or shorten it first, or let the later clips stay.`;
}
/** The film with `later` moved along. */
const along = (seq: Sequence, later: Later, by: Frames): Sequence => {
  const ids = new Set([...later.clips, ...later.cues, ...later.layers].map((o) => o.id));
  return by && ids.size ? shifted(seq, (o) => ids.has(o.id), by) : seq;
};

/** The clip and those it is linked with, at their new speed. */
function atSpeed(seq: Sequence, c: Clip, op: SpeedOp): Clip[] {
  const by = op.duration / c.duration;
  const turn = op.backwards !== backwards(c);
  return groupOf(seq, c).map((p): Clip => {
    const { speed: _was, ramps: _ramps, ...rest } = p;
    const from = turn ? c.start + end(c) - end(p) : p.start;
    const speed = (((p.speed ?? 1) < 0) !== turn ? -1 : 1) * (pace(p) / by);
    const at = (k: { at: Frames }) => Math.round((turn ? p.duration - k.at : k.at) * by);
    return {
      ...rest,
      start: Math.round(c.start + (from - c.start) * by),
      duration: Math.max(1, Math.round(p.duration * by)),
      sourceIn: sourceAt(p, turn ? p.duration : 0),
      ...(Math.abs(speed - 1) < 1e-9 ? {} : { speed }),
      // ponytail: the way into a key isn't turned round here, in demo mode; the engine does.
      ...(p.keyframes ? { keyframes: p.keyframes.map((t) => ({ ...t, keys: t.keys.map((k) => ({ ...k, at: at(k) })).sort((a, b) => a.at - b.at) })) as NonNullable<Clip["keyframes"]> } : {}),
    };
  });
}

/** What is said where a change by hand would be of the whole clip. */
export const VARIES = "Its speed changes on the way, and one speed or length for all of it would undo that. Ask the chat to change it.";

/** Why it can't have this speed, for a person; null when it can. The engine checks the same again. */
export function speedProblem(seq: Sequence, op: SpeedOp): string | null {
  const c = seq.clips.find((x) => x.id === op.clipId);
  if (!c) return "That clip isn’t in the project any more.";
  const group = groupOf(seq, c);
  if (group.some(varies)) return VARIES;
  if (op.push) {
    const by = needed(seq, group, atSpeed(seq, c, op));
    if (by === 0) return null;
    const later = laterThan(seq, group);
    const track = later.clips.map((l) => seq.tracks.find((t) => t.id === l.trackId)).find((t) => t?.locked);
    if (track) return `${track.ref} is locked, so its later clips can’t move along. Unlock it, or let them stay.`;
    const shut = later.groups.find((g) => heldBy(seq.layerGroups, g, "locked"));
    if (shut) return `The group “${shut}” is locked, so it can’t move along. Unlock it, or let the later clips stay.`;
    if (later.cues.length && seq.captions?.locked) return "The captions are locked, so later ones can’t move along. Unlock them, or let the later clips stay.";
    return captionInWay(seq, later, by);
  }
  for (const now of atSpeed(seq, c, op)) {
    const next = Math.min(...seq.clips.filter((o) => o.trackId === now.trackId && o.start >= now.start && !group.some((g) => g.id === o.id)).map((o) => o.start));
    if (end(now) > next) return `That is ${((end(now) - next) / seq.fps).toFixed(2)} s longer than there is room for. Let the later clips move along.`;
  }
  return null;
}

/** As the engine does it: the clip keeps its start, and later ones move along when asked. */
export function applySpeed(seq: Sequence, op: SpeedOp): Sequence {
  const c = seq.clips.find((x) => x.id === op.clipId);
  if (!c || c.still || holds(c)) return seq;
  const group = groupOf(seq, c);
  if (group.some(varies)) return seq;
  const now = atSpeed(seq, c, op);
  const made = new Map(now.map((p) => [p.id, p]));
  const film = op.push ? along(seq, laterThan(seq, group), needed(seq, group, now)) : seq;
  return { ...film, clips: film.clips.map((x) => made.get(x.id) ?? x) };
}

/** After a cut at `op.at`: the later half and all behind it wait while one frame stands still between them. */
export function applyHold(cut: Sequence, op: HoldOp, id: Id): Sequence {
  const before = cut.clips.find((x) => x.id === op.clipId);
  const after = before && cut.clips.find((x) => x.trackId === before.trackId && x.start === op.at);
  if (!before || !after) return cut;
  const film = along(cut, laterThan(cut, groupOf(cut, before), op.at), op.duration);
  const { linkId: _link, keyframes: _keys, ramps: _ramps, ...as } = after;
  // ponytail: without the values its keys had at that moment, in demo mode; the engine keeps them.
  const hold: Clip = { ...as, id, duration: op.duration, speed: 0 };
  return { ...film, clips: [...film.clips, hold] };
}
