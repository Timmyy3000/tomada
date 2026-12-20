import { clipsAt, isAudible } from "./edits";
import { soundOf } from "./properties";
import type { Clip, Frames, Id, Sequence, Track } from "./types";

/*
 * "Lower music during this clip" (Properties 15E), demo-only. The clip itself
 * is the trigger: while it plays and its track is heard, every other track
 * explicitly set to Music goes down by its depth. Nothing is role-wide: other
 * dialogue clips do not trigger it. Mute and solo apply to both sides. The
 * engine's duck is set per track and triggered by roles, so this is not wired.
 */

/** Tracks this clip would lower: other tracks whose role is Music. */
export function duckTargets(seq: Sequence, clip: Clip): Track[] {
  return seq.tracks.filter((t) => t.id !== clip.trackId && t.role === "music");
}

/** Why the switch is unavailable for this clip, or null when it can be used. */
export function duckUnavailable(seq: Sequence, clip: Clip): string | null {
  return duckTargets(seq, clip).length ? null : "No other track is set to Music. Set a track's role to Music to lower it here.";
}

/** Decibels each Music track is lowered by at a frame. The deepest wins; ducks don't add up. */
export function duckingAt(seq: Sequence, frame: Frames): Map<Id, number> {
  const out = new Map<Id, number>();
  for (const c of clipsAt(seq, frame)) {
    const s = soundOf(c);
    if (!s.duck.on || !isAudible(seq, c.trackId)) continue;
    for (const t of duckTargets(seq, c)) {
      if (!isAudible(seq, t.id)) continue;
      out.set(t.id, Math.min(out.get(t.id) ?? 0, s.duck.depthDb));
    }
  }
  return out;
}
