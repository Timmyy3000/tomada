import type { Clip, Id, MediaAsset } from "./types";

/** The length of a made sound that isn't known yet. */
export const UNKNOWN_LENGTH = Number.MAX_SAFE_INTEGER;

/** How long made sounds are, in seconds, by their hash: known once their levels have been read. Until then the engine alone says how far one can be drawn out. */
export const madeSeconds = new Map<Id, number>();
const measured = new WeakMap<MediaAsset, MediaAsset>();

/** What a clip plays: its file, the sound that is made for it, or a scene. Undefined for a title, or when its file is gone. */
export function assetOf(media: readonly MediaAsset[], clip: Clip): MediaAsset | undefined {
  const file = media.find((m) => m.id === clip.assetId);
  if (file || !clip.made) return file ?? clip.scene?.asset;
  const { asset, fps } = clip.made;
  const seconds = madeSeconds.get(clip.assetId);
  if (seconds === undefined) return asset;
  // The same one each time, or its clip would be drawn again with every look.
  if (!measured.has(asset)) measured.set(asset, { ...asset, duration: Math.max(1, Math.round(seconds * fps)) });
  return measured.get(asset);
}

/** What to call a clip: its file's name or its sound's, or "Title" for a text clip; `fallback` when its file is gone. */
export function clipName(media: MediaAsset[], clip: Clip, fallback = "clip"): string {
  if (clip.text) return "Title";
  return assetOf(media, clip)?.name ?? fallback;
}
