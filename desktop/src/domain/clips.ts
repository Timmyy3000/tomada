import type { Clip, MediaAsset } from "./types";

/** What to call a clip: its file's name, or "Title" for a text clip. */
export function clipName(media: MediaAsset[], clip: Clip): string {
  if (clip.text) return "Title";
  return media.find((m) => m.id === clip.assetId)?.name ?? "clip";
}
