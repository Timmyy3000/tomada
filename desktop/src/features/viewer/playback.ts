import { clipsAt, isAudible } from "../../domain/edits";
import { isAudioTrack } from "../timeline/trackStyle";
import type { Clip, Frames, MediaAsset, Sequence } from "../../domain/types";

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

/** Topmost picture under the playhead on a visible track, or null for a gap. */
export function pictureAt(seq: Sequence, media: MediaAsset[], frame: Frames): Layer | null {
  for (const clip of clipsAt(seq, frame)) {
    const track = seq.tracks.find((t) => t.id === clip.trackId);
    if (!track || isAudioTrack(track) || track.hidden) continue;
    const asset = media.find((m) => m.id === clip.assetId);
    if (asset && asset.kind !== "audio") return layerFor(clip, asset, frame, seq.fps);
  }
  return null;
}

/** A sound clip is heard when its track is audible: not muted, and soloed if any track is soloed. Mute wins over solo. */
export const audible = (seq: Sequence, clip: Clip) => {
  const t = seq.tracks.find((x) => x.id === clip.trackId);
  return !!t && isAudioTrack(t) && !t.hidden && isAudible(seq, t.id);
};

/**
 * What to hear. The picture element carries its own sound when its linked
 * audio clip is under the playhead on an audible track; one more audible clip
 * (e.g. music) plays through a separate audio element. Further simultaneous
 * sound clips are not mixed in this preview.
 */
export function soundAt(seq: Sequence, media: MediaAsset[], frame: Frames, picture: Layer | null): { pictureAudible: boolean; extra: Layer | null } {
  const sounds = clipsAt(seq, frame).filter((c) => audible(seq, c));
  const linked = picture?.clip.linkId
    ? sounds.find((c) => c.linkId === picture.clip.linkId && c.assetId === picture.asset.id && c.start === picture.clip.start && c.sourceIn === picture.clip.sourceIn)
    : undefined;
  const other = sounds.find((c) => c !== linked);
  const asset = other && media.find((m) => m.id === other.assetId);
  return { pictureAudible: !!linked, extra: other && asset ? layerFor(other, asset, frame, seq.fps) : null };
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
