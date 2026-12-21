import type { Clip, Frames, Id, Sequence, Transition } from "./types";

/*
 * Transitions on cuts (17C/D/I), as docs/effects-keyframes-transitions.md shapes them. A cut is two
 * clips on one picture track where the first ends exactly where the second starts. A transition runs
 * from `before` frames ahead of the cut to `after` frames past it; the cut, both clips' timing and the
 * sound stay as they are. Sides are frames here; the engine adapter turns them into times.
 */

export interface Cut {
  from: Id;
  to: Id;
  trackId: Id;
  /** The frame where `to` starts. */
  at: Frames;
}

const end = (c: Clip) => c.start + c.duration;
export const transitionsOf = (seq: Sequence): Transition[] => seq.transitions ?? [];

const isPicture = (seq: Sequence, c: Clip) => seq.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V") ?? false;

/** The cuts on a picture track, left to right. */
export function cutsOn(seq: Sequence, trackId: Id): Cut[] {
  // Titles have no cuts yet: the contract's transitions are between media clips.
  const row = seq.clips.filter((c) => c.trackId === trackId && isPicture(seq, c) && !c.text).sort((a, b) => a.start - b.start);
  return row.slice(1).flatMap((b, i) => (end(row[i]!) === b.start ? [{ from: row[i]!.id, to: b.id, trackId, at: b.start }] : []));
}

/** The cut between two clips, if they still meet on one picture track. */
export function cutOf(seq: Sequence, from: Id, to: Id): Cut | undefined {
  const a = seq.clips.find((c) => c.id === from);
  const b = seq.clips.find((c) => c.id === to);
  if (!a || !b || a.text || b.text || a.trackId !== b.trackId || end(a) !== b.start || !isPicture(seq, a)) return undefined;
  return { from, to, trackId: a.trackId, at: b.start };
}

export const transitionAt = (seq: Sequence, from: Id, to: Id) => transitionsOf(seq).find((t) => t.from === from && t.to === to);

/** 17C's starting point: 12 frames at 30 fps, six on each side, so 0.2 s a side at any rate. */
export const defaultSides = (fps: number): Frames => Math.max(1, Math.round(fps * 0.2));

/** The first and last frame it covers. */
export const spanOf = (cut: Cut, t: Pick<Transition, "before" | "after">) => ({ start: cut.at - t.before, end: cut.at + t.after });

/** A dissolve under way: `to` drawn over `from` at opacity `w` (the contract's formula). */
export interface Dissolve {
  from: Id;
  to: Id;
  w: number;
}

/** The dissolve at `frame`, if one runs there. A preview stands in for its cut's own, or adds one. */
export function dissolveAt(seq: Sequence, frame: Frames, preview: Transition | null = null): Dissolve | null {
  const all = transitionsOf(seq).filter((t) => !preview || t.from !== preview.from || t.to !== preview.to);
  for (const t of preview ? [...all, preview] : all) {
    const cut = cutOf(seq, t.from, t.to);
    if (!cut) continue;
    const { start, end } = spanOf(cut, t);
    if (frame >= start && frame < end) return { from: t.from, to: t.to, w: Math.min(1, Math.max(0, (frame - start) / (t.before + t.after))) };
  }
  return null;
}

/**
 * Why the engine would refuse this transition, in words for the user, or null. Mirrors the contract's
 * refusals: clips that don't meet, a negative side or both zero, a side longer than its clip, an overlap
 * with the transition at a clip's other end, or a cut that already has one (other than `t` itself).
 */
export const TITLES = "Titles can't have a transition yet.";

export function transitionProblem(seq: Sequence, t: Transition): string | null {
  const a = seq.clips.find((c) => c.id === t.from);
  const b = seq.clips.find((c) => c.id === t.to);
  if (a?.text || b?.text) return TITLES;
  if (!a || !b || !cutOf(seq, t.from, t.to)) return "A transition needs two clips that meet on one picture track.";
  if (t.before < 0 || t.after < 0 || (t.before === 0 && t.after === 0)) return "A transition needs at least one frame.";
  if (t.before > a.duration) return "It can't start before the first clip does.";
  if (t.after > b.duration) return "It can't end after the second clip does.";
  const others = transitionsOf(seq).filter((o) => o.id !== t.id);
  if (others.some((o) => o.from === t.from && o.to === t.to)) return "This cut already has a transition.";
  const into = others.find((o) => o.to === t.from);
  if (into && into.after + t.before > a.duration) return "It would overlap the transition at the other end of the first clip.";
  const out = others.find((o) => o.from === t.to);
  if (out && t.after + out.before > b.duration) return "It would overlap the transition at the other end of the second clip.";
  return null;
}

/**
 * After an edit, as the engine does: a transition whose clips no longer meet is removed, and a side
 * longer than its clip is shortened to fit. Returns the sequence unchanged when nothing needs it.
 */
// ponytail: two transitions that then overlap on one clip aren't shortened in proportion as the contract says; the
// engine's own commit wins in engine mode, and the demo leaves them be.
export function settleTransitions(seq: Sequence): Sequence {
  const list = seq.transitions;
  if (!list?.length) return seq;
  const kept = list.flatMap((t) => {
    if (!cutOf(seq, t.from, t.to)) return [];
    const a = seq.clips.find((c) => c.id === t.from)!;
    const b = seq.clips.find((c) => c.id === t.to)!;
    const before = Math.min(t.before, a.duration);
    const after = Math.min(t.after, b.duration);
    return [before === t.before && after === t.after ? t : { ...t, before, after }];
  });
  if (kept.length === list.length && kept.every((t, i) => t === list[i])) return seq;
  const { transitions: _old, ...rest } = seq;
  return kept.length ? { ...rest, transitions: kept } : rest;
}

/** Transitions in `before` that are gone from `after`, for the note an edit that separated clips leaves. */
export const droppedTransitions = (before: Sequence, after: Sequence, removed: Id[] = []): Transition[] =>
  transitionsOf(before).filter((t) => !removed.includes(t.id) && !transitionsOf(after).some((n) => n.id === t.id));

/** A transition id not yet used in the sequence. */
export function newTransitionId(seq: Sequence): Id {
  const taken = new Set(transitionsOf(seq).map((t) => t.id));
  let i = 1;
  while (taken.has(`tr${i}`)) i++;
  return `tr${i}`;
}
