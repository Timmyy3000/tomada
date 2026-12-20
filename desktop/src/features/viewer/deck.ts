import { clipEnd } from "../../domain/edits";
import type { Frames, MediaAsset, Sequence } from "../../domain/types";
import { continues, isCut, pictureAt, shownOf, soundAt, type Layer, type Shown } from "./playback";

/**
 * A deck is a small fixed pool of media elements of one kind (pictures or sounds).
 * One slot plays what is under the playhead; another loads and pre-seeks the next
 * clip before the cut, so the cut is a swap between two ready elements instead of
 * one element reloading (which shows black until the new file decodes).
 */
export const DECK_SIZE = 2;
/** How far ahead (seconds) the standby slot loads the next clip. */
export const LOOKAHEAD_S = 2;

/** What a slot holds: one clip (or a source file), and the media time it should sit at. */
export interface Load {
  key: string;
  assetUrl: string;
  shown: Shown;
  time: number;
}

export const loadKey = (s: Shown) => `${s.assetId}|${s.start ?? "src"}|${s.sourceIn ?? ""}|${s.duration ?? ""}`;

export function loadOf(layer: Layer | { asset: MediaAsset; time: number } | null | undefined): Load | null {
  const shown = shownOf(layer);
  if (!layer || !shown || !layer.asset.url) return null;
  return { key: loadKey(shown), assetUrl: layer.asset.url, shown, time: layer.time };
}

export interface Plan {
  slots: (Load | null)[];
  /** Slot playing what is under the playhead, or null in a gap. */
  active: number | null;
  /** Slot holding the next clip, ready for the cut. */
  standby: number | null;
}

/**
 * Assigns `cur` and `next` to slots. Pure and idempotent: the same inputs give the same plan.
 * `held` is the slot on screen now; it is never reassigned, so its last frame can stay up
 * until the incoming slot has a frame.
 */
export function planDeck(prev: readonly (Load | null)[], cur: Load | null, next: Load | null, held: number | null): Plan {
  const slots = prev.slice();
  const holds = (i: number, l: Load) => {
    const s = slots[i];
    return !!s && (s.key === l.key || (s.assetUrl === l.assetUrl && continues(s.shown, l.shown)));
  };
  let active: number | null = null;
  if (cur) {
    active = slots.findIndex((_, i) => holds(i, cur));
    if (active < 0) active = pickFree(slots, [held], next);
    if (active !== null) slots[active] = cur;
  }
  let standby: number | null = null;
  if (next && next.key !== cur?.key) {
    const i = slots.findIndex((s, j) => j !== active && s?.key === next.key);
    standby = i >= 0 ? i : pickFree(slots, [active, held], null);
    // A standby keeps its pre-seeked time; only a new assignment moves it.
    if (standby !== null && slots[standby]?.key !== next.key) slots[standby] = next;
  }
  return { slots, active, standby };
}

/** A slot not in `taken`: an empty one first, then one not holding `keep`. Null when every slot is taken. */
function pickFree(slots: (Load | null)[], taken: (number | null)[], keep: Load | null): number | null {
  const free = slots.map((_, i) => i).filter((i) => !taken.includes(i));
  if (free.length === 0) return null;
  return free.find((i) => !slots[i]) ?? free.find((i) => slots[i]?.key !== keep?.key) ?? free[0]!;
}

/** Clip edges after `frame`, nearest first, within `within` frames. */
function edgesAfter(seq: Sequence, frame: Frames, within: Frames): Frames[] {
  const set = new Set<Frames>();
  for (const c of seq.clips) for (const e of [c.start, clipEnd(c)]) if (e > frame && e <= frame + within) set.add(e);
  return [...set].sort((a, b) => a - b);
}

/**
 * The next picture and sound that differ from what plays now, within the lookahead,
 * each with the media time it starts at. At or past the end, play restarts from the top,
 * so what's at frame 0 is next.
 */
export function upcoming(seq: Sequence, media: MediaAsset[], frame: Frames, total: Frames): { picture: Layer | null; sound: Layer | null } {
  const nowPic = pictureAt(seq, media, frame);
  const nowSound = soundAt(seq, media, frame, nowPic).extra;
  let picture: Layer | null = null;
  let sound: Layer | null = null;
  const edges = frame >= total ? [0] : edgesAfter(seq, frame, Math.round(LOOKAHEAD_S * seq.fps));
  for (const e of edges) {
    const p = pictureAt(seq, media, e);
    if (!picture && p && p.asset.kind === "video" && isCut(shownOf(nowPic), shownOf(p))) picture = p;
    const s = soundAt(seq, media, e, p).extra;
    if (!sound && s && isCut(shownOf(nowSound), shownOf(s))) sound = s;
    if (picture && sound) break;
  }
  return { picture, sound };
}
