import { clipEnd, clipsAt } from "../../domain/edits";
import { mixAt, type Voice } from "../../domain/mix";
import { covers, placedAt } from "../../domain/properties";
import { isAudioTrack } from "../timeline/trackStyle";
import type { Clip, Frames, Id, MediaAsset, Sequence } from "../../domain/types";

export interface Layer {
  clip: Clip;
  asset: MediaAsset;
  /** Seconds into the source file. */
  time: number;
}

const layerFor = (clip: Clip, asset: MediaAsset, frame: Frames, fps: number): Layer => ({
  clip,
  asset,
  time: (frame - clip.start + clip.sourceIn) / fps,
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
    if (!track || isAudioTrack(track) || track.hidden) continue;
    const asset = media.find((m) => m.id === clip.assetId);
    if (!asset || asset.kind === "audio") continue;
    out.push(layerFor(clip, asset, frame, seq.fps));
    if (covers(seq.frame, placedAt(seq.frame, clip, asset, frame))) break;
  }
  return out.reverse();
}

/** Topmost picture under the playhead on a visible track, or null for a gap. */
export const pictureAt = (seq: Sequence, media: MediaAsset[], frame: Frames): Layer | null => picturesAt(seq, media, frame).at(-1) ?? null;

/** How far ahead (seconds) the standby element loads the next top picture. */
export const LOOKAHEAD_S = 2;

/**
 * The next top picture that is a real cut from the one shown now, within the lookahead, at the media time it
 * starts at: what the standby element loads and seeks before the cut. At or past the end play restarts from
 * the top, so what's at frame 0 is next. Null when nothing cuts in time, or the next picture is a still.
 */
export function nextPicture(seq: Sequence, media: MediaAsset[], frame: Frames, total: Frames): Layer | null {
  const now = shownOf(pictureAt(seq, media, frame));
  const within = frame + Math.round(LOOKAHEAD_S * seq.fps);
  const edges = frame >= total ? [0] : [...new Set(seq.clips.flatMap((c) => [c.start, clipEnd(c)]))].filter((e) => e > frame && e <= within).sort((a, b) => a - b);
  for (const e of edges) {
    const p = pictureAt(seq, media, e);
    if (p && isCut(now, shownOf(p))) return p.asset.kind === "video" ? p : null;
  }
  return null;
}

/**
 * What to hear: every heard sound clip under the playhead at the level the
 * engine mixes it (domain/mix). A voice that is the picture's own file at the
 * picture's own time (its sound clip, linked or not) is carried by the picture
 * element, which keeps lip sync; the rest play through the pooled sound elements.
 */
export function voicesAt(seq: Sequence, media: MediaAsset[], frame: Frames, picture: Layer | null): { carried: Voice | null; others: Voice[]; dropped: number } {
  const { voices, dropped } = mixAt(seq, media, frame);
  const carried = (picture && voices.find((v) => v.asset.id === picture.asset.id && Math.abs(v.time - picture.time) < 0.5 / seq.fps)) || null;
  return { carried, others: voices.filter((v) => v !== carried), dropped };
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

/** The source range Add would use: marks when set, otherwise the whole file. */
export function sourceRange(markIn: Frames | null, markOut: Frames | null, assetDuration: Frames): { start: Frames; end: Frames } {
  const start = markIn ?? 0;
  const end = markOut !== null && markOut > start ? markOut : assetDuration;
  return { start, end: Math.max(end, start + 1) };
}

/** Message for a picture that failed to load. */
export function mediaErrorMessage(asset: MediaAsset): string {
  return asset.url?.startsWith("/demo/") ? "Demo media isn't generated yet. Run bun run fixtures:media." : `Can't play ${asset.name}. The file may have moved.`;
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
 * there (stutter); 0.75 s seeks once on both. The picture carries its own
 * sound, so lip sync holds; the offset against other sounds is left until
 * per-layer decks seek the next clip before its cut.
 */
export function shouldSeek(cut: boolean, playing: boolean, current: number, target: number, seeking = false): boolean {
  if (cut || !playing) return true;
  return !seeking && Math.abs(current - target) > DRIFT_TOLERANCE;
}
const DRIFT_TOLERANCE = 0.75;

/** What a media element is showing, for telling a real cut from a split joint. */
export interface Shown {
  assetId: string;
  /** Timeline start and source in of the clip; absent when previewing a source file. */
  start?: Frames;
  sourceIn?: Frames;
  duration?: Frames;
}

/** True when `next` carries straight on from `prev`: same file, adjacent on the timeline, contiguous in the source. */
export function continues(prev: Shown | undefined, next: Shown | undefined): boolean {
  if (!prev || !next || prev.assetId !== next.assetId) return false;
  if (prev.start === undefined || next.start === undefined) return prev.start === next.start;
  return prev.start + prev.duration! === next.start && prev.sourceIn! + prev.duration! === next.sourceIn;
}

/** Whether the change from `prev` to `next` is a cut that needs a seek. */
export function isCut(prev: Shown | undefined, next: Shown | undefined): boolean {
  if (prev === next) return false;
  if (prev && next && prev.assetId === next.assetId && prev.start === next.start && prev.sourceIn === next.sourceIn && prev.duration === next.duration) return false;
  return !continues(prev, next);
}

export const shownOf = (layer: { asset: { id: string }; clip?: { start: Frames; sourceIn: Frames; duration: Frames } } | null | undefined): Shown | undefined =>
  layer ? { assetId: layer.asset.id, ...(layer.clip ? { start: layer.clip.start, sourceIn: layer.clip.sourceIn, duration: layer.clip.duration } : {}) } : undefined;
