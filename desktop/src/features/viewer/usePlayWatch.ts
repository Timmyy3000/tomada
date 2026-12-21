import { useEffect, type RefObject } from "react";
import { clearUnplayable, playVerdict, reportUnplayable, WATCH_SECONDS, type PlaySample } from "../../adapter/playability";
import type { MediaAsset } from "../../domain/types";

type Counted = HTMLMediaElement & { webkitVideoDecodedByteCount?: number; webkitAudioDecodedByteCount?: number };

const TICK_MS = 500;
/** Clock moves bigger than this between ticks are seeks, not playback. */
const MAX_STEP = 2;

/**
 * Watches an element while it plays `asset`: a clock that doesn't move, or a
 * picture or sound that never decodes a byte, is reported once per file
 * (adapter/playability decides what that means). Nothing else changes.
 */
export function usePlayWatch(
  ref: RefObject<HTMLMediaElement | null>,
  asset: MediaAsset | undefined,
  url: string | undefined,
  playing: boolean,
  element: "picture" | "sound",
  /** Picture only: it plays its file's sound now (the mix's carried voice), so it may clear a sound finding. */
  carriesSound = false,
) {
  useEffect(() => {
    const el = ref.current as Counted | null;
    if (!el || !asset || !url || !playing) return;
    let played = 0;
    let advanced = 0;
    let last = el.currentTime;
    const timer = setInterval(() => {
      if (!el.paused) played += TICK_MS / 1000;
      const step = el.currentTime - last;
      last = el.currentTime;
      if (step > 0 && step < MAX_STEP) advanced += step;
      if (played < WATCH_SECONDS) return;
      const sample: PlaySample = { played, advanced, videoBytes: el.webkitVideoDecodedByteCount, audioBytes: el.webkitAudioDecodedByteCount };
      const v = playVerdict(sample, element, asset);
      if (v) reportUnplayable(asset, v);
      // It played: the clock ran and, for video, a picture with a size decoded. A remembered finding about
      // what this element plays no longer holds. A sound element clears only sound (the whole file when the
      // file is only sound): another clip of the same file can play its sound while its picture can't decode.
      // The picture also clears sound once the sound it carries decodes: it is the only watcher of that sound. Not
      // when it doesn't carry it: a sound element playing another clip of the file owns that finding.
      else if (advanced >= 0.1 && (element === "sound" || asset.kind !== "video" || (el instanceof HTMLVideoElement && el.videoWidth > 0)))
        clearUnplayable(
          asset,
          element === "sound"
            ? asset.kind === "audio" ? ["sound", "file"] : ["sound"]
            : carriesSound && asset.hasAudio && (sample.audioBytes ?? 0) > 0 ? ["picture", "sound", "file"] : ["picture", "file"],
        );
      clearInterval(timer);
    }, TICK_MS);
    return () => clearInterval(timer);
  }, [ref, asset, url, playing, element, carriesSound]);
}
