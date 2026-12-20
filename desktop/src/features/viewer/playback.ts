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
 * Whether a media element must seek to `target`. While playing, small drift is
 * tolerated so playback stays smooth. At a cut (a different clip, even from the
 * same file) the tolerance drops to about a frame: a removed stretch is skipped,
 * but a razor joint over contiguous source plays straight through.
 */
export function shouldSeek(cut: boolean, playing: boolean, current: number, target: number): boolean {
  if (!playing) return true;
  return Math.abs(current - target) > (cut ? CUT_TOLERANCE : DRIFT_TOLERANCE);
}
const DRIFT_TOLERANCE = 0.25;
const CUT_TOLERANCE = 0.05;
