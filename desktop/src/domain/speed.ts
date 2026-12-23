import type { Clip, Frames, Id, Sequence } from "./types";

/*
 * How fast a clip goes through its file (docs/speed.md). One rule gives every place in it: where it starts, and the time
 * into the clip times its speed. Without a speed it goes as filmed; at 0 it holds one frame; below 0 it goes back.
 */

/** In percent, as the engine takes them. */
export const SPEEDS = { least: 1, most: 10000 };

export const holds = (c: Clip) => c.speed === 0;
export const backwards = (c: Clip) => (c.speed ?? 1) < 0;
/** How fast, whichever way; 1 for a held frame, by which nothing is divided. */
export const pace = (c: Clip) => Math.abs(c.speed || 1);
/** Where in its file it is, `into` frames after its start. */
export const sourceAt = (c: Clip, into: Frames) => c.sourceIn + into * (c.speed ?? 1);
/** How much of its file it plays. */
export const played = (c: Clip) => c.duration * pace(c);
/** The stretch of its file, from the earliest to the latest. */
export function sourceSpan(c: Clip): [Frames, Frames] {
  if (holds(c)) return [c.sourceIn, c.sourceIn + 1];
  const end = sourceAt(c, c.duration);
  return c.sourceIn <= end ? [c.sourceIn, end] : [end, c.sourceIn];
}

/** How much longer it can get at each end before its file ends. An image and a held frame go on for as long as is wanted. */
export function room(c: Clip, asset: Frames): { start: Frames; end: Frames } {
  if (c.still || holds(c)) return { start: Infinity, end: Infinity };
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

/** "80%, backwards", as a section's state and aloud. Null when it goes as filmed. */
export function speedWords(c: Clip): string | null {
  if (c.speed === undefined) return null;
  if (holds(c)) return "Held frame";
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
/** What comes after them on their tracks (at `from` or later), with all that is linked with, wherever it begins: so a sound that begins before its picture still does. */
export function laterThan(seq: Sequence, group: readonly Clip[], from?: Frames, tracks = group.map((g) => g.trackId)): Clip[] {
  const others = seq.clips.filter((c) => !group.some((g) => g.id === c.id));
  const on = others.filter((c) => tracks.includes(c.trackId) && c.start >= (from ?? lastEnd(group, c.trackId)));
  const links = new Set(on.flatMap((c) => c.linkId ?? []));
  return others.filter((c) => on.includes(c) || (c.linkId !== undefined && links.has(c.linkId)));
}
/** What waits behind a held frame: on its own track, and on those of the sound of the clip it was cut from. */
export function behindHold(seq: Sequence, hold: Clip): Clip[] {
  const beside = seq.clips.filter((c) => c.trackId === hold.trackId && c.assetId === hold.assetId && (end(c) === hold.start || c.start === end(hold)));
  return laterThan(seq, [hold], end(hold), [hold.trackId, ...beside.flatMap((c) => groupOf(seq, c).map((p) => p.trackId))]);
}
/** How far later clips go when `group` is `made`: as much as the track needs that needs most. */
function needed(seq: Sequence, group: readonly Clip[], made: readonly Clip[]): Frames {
  const tracks = [...new Set(group.map((c) => c.trackId))].filter((t) => seq.clips.some((c) => c.trackId === t && !group.some((g) => g.id === c.id) && c.start >= lastEnd(group, t)));
  return tracks.length ? Math.max(...tracks.map((t) => lastEnd(made, t) - lastEnd(group, t))) : 0;
}

/** The clip and those it is linked with, at their new speed. */
function atSpeed(seq: Sequence, c: Clip, op: SpeedOp): Clip[] {
  const by = op.duration / c.duration;
  const turn = op.backwards !== backwards(c);
  return groupOf(seq, c).map((p): Clip => {
    const { speed: _was, ...rest } = p;
    const from = turn ? c.start + end(c) - end(p) : p.start;
    const speed = (((p.speed ?? 1) < 0) !== turn ? -1 : 1) * (pace(p) / by);
    const at = (k: { at: Frames }) => Math.round((turn ? p.duration - k.at : k.at) * by);
    return {
      ...rest,
      start: Math.round(c.start + (from - c.start) * by),
      duration: Math.max(1, Math.round(p.duration * by)),
      sourceIn: turn ? sourceAt(p, p.duration) : p.sourceIn,
      ...(Math.abs(speed - 1) < 1e-9 ? {} : { speed }),
      // ponytail: the way into a key isn't turned round here, in demo mode; the engine does.
      ...(p.keyframes ? { keyframes: p.keyframes.map((t) => ({ ...t, keys: t.keys.map((k) => ({ ...k, at: at(k) })).sort((a, b) => a.at - b.at) })) as NonNullable<Clip["keyframes"]> } : {}),
    };
  });
}

/** Why it can't have this speed, for a person; null when it can. The engine checks the same again. */
export function speedProblem(seq: Sequence, op: SpeedOp): string | null {
  const c = seq.clips.find((x) => x.id === op.clipId);
  if (!c) return "That clip isn’t in the project any more.";
  const group = groupOf(seq, c);
  if (op.push) {
    const held = needed(seq, group, atSpeed(seq, c, op)) === 0 ? undefined : laterThan(seq, group).map((l) => seq.tracks.find((t) => t.id === l.trackId)).find((t) => t?.locked);
    return held ? `${held.ref} is locked, so its later clips can’t move along. Unlock it, or let them stay.` : null;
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
  const now = atSpeed(seq, c, op);
  const made = new Map(now.map((p) => [p.id, p]));
  const by = needed(seq, group, now);
  if (op.push) for (const l of laterThan(seq, group)) made.set(l.id, { ...l, start: l.start + by });
  return { ...seq, clips: seq.clips.map((x) => made.get(x.id) ?? x) };
}

/** After a cut at `op.at`: the later half and all behind it wait while one frame stands still between them. */
export function applyHold(cut: Sequence, op: HoldOp, id: Id): Sequence {
  const before = cut.clips.find((x) => x.id === op.clipId);
  const after = before && cut.clips.find((x) => x.trackId === before.trackId && x.start === op.at);
  if (!before || !after) return cut;
  const behind = new Set(laterThan(cut, groupOf(cut, before), op.at).map((c) => c.id));
  const { linkId: _link, keyframes: _keys, ...as } = after;
  // ponytail: without the values its keys had at that moment, in demo mode; the engine keeps them.
  const hold: Clip = { ...as, id, duration: op.duration, speed: 0 };
  return { ...cut, clips: [...cut.clips.map((c) => (behind.has(c.id) ? { ...c, start: c.start + op.duration } : c)), hold] };
}
