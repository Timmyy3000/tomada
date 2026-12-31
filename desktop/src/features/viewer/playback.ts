import { assetOf } from "../../domain/clips";
import { clipEnd, clipsAt } from "../../domain/edits";
import { mixAt, type Voice } from "../../domain/mix";
import { heldBy } from "../../domain/layers";
import { sameWay, sourceAt } from "../../domain/speed";
import { covers, placedAt } from "../../domain/properties";
import { isAudioTrack } from "../timeline/trackStyle";
import { trace } from "./trace";
import type { Dissolve } from "../../domain/transitions";
import type { Clip, Frames, Id, MediaAsset, Ramp, Sequence } from "../../domain/types";

export interface Layer {
  clip: Clip;
  asset: MediaAsset;
  /** Seconds into the source file. */
  time: number;
}

const layerFor = (clip: Clip, asset: MediaAsset, frame: Frames, fps: number): Layer => ({
  clip,
  asset,
  // Past its own ends a clip runs on in its source (a dissolve); before the file starts it holds the first frame.
  time: Math.max(0, sourceAt(clip, frame - clip.start) / fps),
});

/** Picture layers preview decodes at once (each is a decoding element); the export composites them all. */
export const MAX_LAYERS = 3;

/**
 * The pictures the engine composites at `frame`, bottom first: from the top visible track down to the
 * first picture that covers the frame (no transform, framed over the whole frame), which hides the rest.
 */
export function picturesAt(seq: Sequence, media: MediaAsset[], frame: Frames): Layer[] {
  const out: Layer[] = [];
  for (const clip of clipsAt(seq, frame)) {
    const track = seq.tracks.find((t) => t.id === clip.trackId);
    if (!track || isAudioTrack(track) || track.hidden || heldBy(seq.layerGroups, clip.group, "hidden")) continue;
    const asset = assetOf(media, clip);
    if (!asset || asset.kind === "audio") continue;
    out.push(layerFor(clip, asset, frame, seq.fps));
    // Through the clear parts of an image or a video what is below shows.
    if (!asset.clear && !clip.clear && covers(seq.frame, placedAt(seq.frame, clip, asset, frame))) break;
  }
  return out.reverse();
}

/**
 * The pictures with a dissolve's other clip put in beside the one showing: `to` just over `from` before the cut,
 * `from` just under `to` after it, each at its own source time (the contract has both run past the cut).
 */
export function withDissolve(layers: Layer[], seq: Sequence, media: MediaAsset[], frame: Frames, d: Dissolve | null): Layer[] {
  if (!d) return layers;
  const i = layers.findIndex((l) => l.clip.id === d.from);
  const j = layers.findIndex((l) => l.clip.id === d.to);
  if ((i < 0) === (j < 0)) return layers;
  const clip = seq.clips.find((c) => c.id === (i < 0 ? d.from : d.to));
  const asset = clip && assetOf(media, clip);
  // With a side that is hidden it is a cut.
  if (!clip || !asset || asset.kind === "audio" || heldBy(seq.layerGroups, clip.group, "hidden")) return layers;
  const at = i < 0 ? j : i + 1;
  return [...layers.slice(0, at), layerFor(clip, asset, frame, seq.fps), ...layers.slice(at)];
}

/** Topmost picture under the playhead on a visible track, or null for a gap. */
export const pictureAt = (seq: Sequence, media: MediaAsset[], frame: Frames): Layer | null => picturesAt(seq, media, frame).at(-1) ?? null;

/** How far ahead (seconds) the standby element loads the next top picture. */
export const LOOKAHEAD_S = 2;

/**
 * A playhead paused this long (ms) has settled: the standby elements load what follows it, as they do while playing.
 * Loading only from Play left a cut within the first second or so late: a seek 73 s into the talking head takes 1.2 s,
 * so from 27.8 s the sound at 28.3 and its picture at 28.6 both came in late and out of step (L16-L22).
 */
export const LOOKAHEAD_SETTLE_MS = 250;

/** Pictures the standby elements load ahead of their cut: back-to-back short shots need more than one. */
export const STANDBY_PICTURES = 2;

/**
 * The next top pictures that are real cuts, within the lookahead, soonest first, each at the media time it starts
 * at: what the standby elements load and seek before their cuts. An image is one of them: a large photo takes a
 * moment too. At or past the end play restarts from the top, so what's at frame 0 is next.
 */
export function nextPictures(seq: Sequence, media: MediaAsset[], frame: Frames, total: Frames): Layer[] {
  let now = shownOf(pictureAt(seq, media, frame));
  const within = frame + Math.round(LOOKAHEAD_S * seq.fps);
  const edges = frame >= total ? [0] : [...new Set(seq.clips.flatMap((c) => [c.start, clipEnd(c)]))].filter((e) => e > frame && e <= within).sort((a, b) => a - b);
  const out: Layer[] = [];
  for (const e of edges) {
    const p = pictureAt(seq, media, e);
    const shown = shownOf(p);
    if (p && isCut(now, shown)) out.push(p);
    now = shown;
    if (out.length === STANDBY_PICTURES) break;
  }
  return out;
}

/** The start last traced as overflowing, so a trace names it once rather than every frame. */
let lastOverflow: Frames = -1;

/** Sounds the standby elements load ahead of their start, soonest first. */
export const STANDBY_VOICES = 2;

/**
 * The sounds that start within the lookahead, at the level and source time they start at: what the standby sound
 * elements load and seek before their start, so a sound arriving at a cut doesn't wait on a load. One running straight
 * on from a sound heard now (a split joint) is left out: it takes that sound's element over at the joint. At or past
 * the end play restarts from the top, so what starts at frame 0 is next.
 */
export function nextVoices(seq: Sequence, media: MediaAsset[], frame: Frames, total: Frames, heard: readonly Voice[]): Voice[] {
  const within = frame + Math.round(LOOKAHEAD_S * seq.fps);
  const starts = frame >= total ? [0] : [...new Set(seq.clips.map((c) => c.start))].filter((s) => s > frame && s <= within).sort((a, b) => a - b);
  const out: Voice[] = [];
  // Each heard sound hands its element to one heir only, as assignElements does: a second sound carrying on from
  // the same one (a split copied to another track) needs a standby of its own.
  const reserved = new Set<Voice>();
  for (const s of starts) {
    for (const v of mixAt(seq, media, s).voices) {
      // A file that can't play here (missing, outside the workspace) is never loaded ahead: it would only fail early.
      if (v.asset.status === "missing" || v.asset.status === "noPreview" || v.clip.start !== s) continue;
      const heir = heard.find((h) => !reserved.has(h) && continues(shownOf(h), shownOf(v)));
      if (heir) {
        reserved.add(heir);
        continue;
      }
      // Full: the rest wait for a standby to start. Traced, not silent: a sound starting cold may come in late.
      if (out.length === STANDBY_VOICES) {
        if (s !== lastOverflow) trace("standbyOverflow", null, { frame, start: s, clip: v.clip.id });
        lastOverflow = s;
        return out;
      }
      out.push(v);
    }
  }
  return out;
}

/**
 * Sounds a playback frame jump stepped over whole: they start after `from` and end by `to`, so no frame the playhead
 * showed had them under it (a 1-frame sound effect at 30 when a slow frame went 29 -> 31). The viewer plays each
 * from its start for its length rather than dropping it. A jump longer than MAX_JUMP_S is a seek, not a slow frame.
 * ponytail: tells a seek from a stall by size only; a short click-seek forward replays what it crossed.
 */
export const MAX_JUMP_S = 0.5;
export function jumpedVoices(seq: Sequence, media: MediaAsset[], from: Frames, to: Frames): Voice[] {
  if (to <= from + 1 || to - from > MAX_JUMP_S * seq.fps) return [];
  const starts = new Set(seq.clips.filter((c) => c.start > from && clipEnd(c) <= to).map((c) => c.start));
  return [...starts].flatMap((s) => mixAt(seq, media, s).voices.filter((v) => v.clip.start === s && clipEnd(v.clip) <= to));
}

/** Sound elements for `ids`: a voice keeps the element it has, so nothing playing is moved; new ones take free elements. */
export function assignSlots(prev: readonly (Id | null)[], ids: Id[]): (Id | null)[] {
  const next = prev.map((id) => (id !== null && ids.includes(id) ? id : null));
  for (const id of ids) {
    if (next.includes(id)) continue;
    const free = next.indexOf(null);
    if (free >= 0) next[free] = id;
  }
  return next;
}

/**
 * The pooled elements' items after `prev`: an item keeps its element, so nothing playing is moved; one running straight
 * on from what an element showed (a split joint) takes that element over, never a reload, and each such heir is taken
 * by one element only; the rest take free elements. Items with no free element are left out, last first.
 */
export function assignElements<T extends { key: Id }>(prev: readonly (T | undefined)[], wanted: readonly T[], shown: (t: T) => Shown | undefined): (T | undefined)[] {
  const keys = wanted.map((t) => t.key);
  const taken = new Set(prev.flatMap((t) => (t && keys.includes(t.key) ? [t.key] : [])));
  const ids = prev.map((p) => {
    if (!p || keys.includes(p.key)) return p?.key ?? null;
    const heir = wanted.find((t) => !taken.has(t.key) && continues(shown(p), shown(t)));
    if (!heir) return null;
    taken.add(heir.key);
    return heir.key;
  });
  return assignSlots(ids, keys).map((id) => wanted.find((t) => t.key === id));
}

/** The source range Add would use: marks when set, otherwise the whole file. */
export function sourceRange(markIn: Frames | null, markOut: Frames | null, assetDuration: Frames): { start: Frames; end: Frames } {
  const start = markIn ?? 0;
  const end = markOut !== null && markOut > start ? markOut : assetDuration;
  return { start, end: Math.max(end, start + 1) };
}

/** Message for a picture that failed to load. */
export function mediaErrorMessage(asset: MediaAsset): string {
  if (asset.status === "noPreview" && asset.statusDetail) return `Can’t play ${asset.name}. ${asset.statusDetail}`;
  return asset.url?.startsWith("/demo/") ? "Demo media isn’t generated yet. Run bun run fixtures:media." : `Can’t play ${asset.name}. The file may have moved.`;
}

/**
 * Whether a media element must seek to `target`. A cut that jumps in the source
 * (a removed stretch, however short, or a different file) always seeks; a joint
 * over contiguous source (a plain split) is not a cut and plays straight through.
 *
 * While playing, drift is corrected only once a seek has landed, and only past
 * 0.75 s. A seek into a file with sparse keyframes (a timelapse with one
 * every 8 s) takes ~0.3 s to decode; re-seeking every time the playhead pulled
 * 0.25 s ahead restarted that decode over and over and left the viewer black
 * for the whole clip (MCP Test, 0:24). Measured in Edge: a seek lands 0.3 s
 * behind on that timelapse and 0.46-0.50 s behind on the talking head at
 * 73 s (keyframe 7 s earlier, MCP Test 0:28.6), so 0.5 s sometimes re-seeked
 * there (stutter); 0.75 s seeks once on both. At a cut the standby elements
 * have already seeked the next picture and the next sounds, so they start
 * together from frames they hold.
 */
export function shouldSeek(cut: boolean, playing: boolean, current: number, target: number, seeking = false): boolean {
  if (cut) return true;
  // Paused: only when it isn't there already. A seek in flight reads back as its target, so asking again for the
  // same time (every render of a paused standby) would only restart it, and it would never land (WebView2, 0:28.6).
  if (!playing) return Math.abs(current - target) > SAME_TIME;
  return !seeking && Math.abs(current - target) > DRIFT_TOLERANCE;
}
const DRIFT_TOLERANCE = 0.75;

/**
 * Where to put the element for media time `t`: half a millisecond past it. Chromium keeps a seek in whole
 * microseconds rounded down but a frame's start rounded to nearest, so a seek to exactly 176/30 s (5 866 666.67 us)
 * lands at ...666, before frame 176's ...667, and shows frame 175 (every frame whose start ends in .67 us). Half a
 * millisecond is inside the frame at any rate and under SAME_TIME, so a paused element there reads as already there.
 */
export const seekTime = (t: number): number => t + SEEK_NUDGE;
const SEEK_NUDGE = 0.0005;
/** Closer than this (seconds) is the same time: far under a frame, over float noise. */
const SAME_TIME = 0.001;

/**
 * Lip sync: a sound and a picture of the same file on the same mapping (a linked clip pair) play the same media
 * time. Each keeps to the playhead only within DRIFT_TOLERANCE, which left speech up to 0.75 s off the mouth after
 * a slow video seek. So the sound follows the picture's own clock instead, within this many frames. Only the sound
 * moves: an audio seek is cheap, a video seek restarts a decode.
 */
export const LIP_TOLERANCE_FRAMES = 1.5;
export const sameMapping = (a: Shown | undefined, b: Shown | undefined): boolean =>
  !!a && !!b && a.assetId === b.assetId && a.start !== undefined && b.start !== undefined && !a.ramps && !b.ramps && a.start - (a.sourceIn ?? 0) === b.start - (b.sourceIn ?? 0);

/** What a media element is showing, for telling a real cut from a split joint. */
export interface Shown {
  assetId: string;
  /** Timeline start and source in of the clip; absent when previewing a source file. */
  start?: Frames;
  sourceIn?: Frames;
  duration?: Frames;
  /** Of the clip, where it isn't as filmed. */
  speed?: number;
  ramps?: Ramp[];
}

const wayOf = (s: Shown) => ({ ...s, sourceIn: s.sourceIn ?? 0 });

/** True when `next` carries straight on from `prev`: same file, adjacent on the timeline, contiguous in the source. */
export function continues(prev: Shown | undefined, next: Shown | undefined): boolean {
  if (!prev || !next || prev.assetId !== next.assetId) return false;
  if (prev.start === undefined || next.start === undefined) return prev.start === next.start;
  if (prev.ramps || next.ramps) return prev.start + prev.duration! === next.start && Math.abs(sourceAt(wayOf(prev), prev.duration!) - sourceAt(wayOf(next), 0)) < 1e-6;
  return prev.speed === next.speed && prev.start + prev.duration! === next.start && prev.sourceIn! + prev.duration! * (prev.speed ?? 1) === next.sourceIn;
}

/** Whether the change from `prev` to `next` is a cut that needs a seek. */
export function isCut(prev: Shown | undefined, next: Shown | undefined): boolean {
  if (prev === next) return false;
  if (prev && next && prev.assetId === next.assetId && prev.start === next.start && prev.sourceIn === next.sourceIn && prev.duration === next.duration && (!(prev.ramps || next.ramps) || sameWay(wayOf(prev), wayOf(next)))) return false;
  return !continues(prev, next);
}

export const shownOf = (layer: { asset: { id: string }; clip?: { start: Frames; sourceIn: Frames; duration: Frames; speed?: number; ramps?: Ramp[] } } | null | undefined): Shown | undefined =>
  layer ? { assetId: layer.asset.id, ...(layer.clip ? { start: layer.clip.start, sourceIn: layer.clip.sourceIn, duration: layer.clip.duration, ...(layer.clip.speed === undefined ? {} : { speed: layer.clip.speed }), ...(layer.clip.ramps ? { ramps: layer.clip.ramps } : {}) } : {}) } : undefined;
