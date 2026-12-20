import type { Clip, MediaAsset } from "./types";

/** What to call a clip: its file's name, or "Title" for a text clip; `fallback` when its file is gone. */
export function clipName(media: MediaAsset[], clip: Clip, fallback = "clip"): string {
  if (clip.text) return "Title";
  return media.find((m) => m.id === clip.assetId)?.name ?? fallback;
}
