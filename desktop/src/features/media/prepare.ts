import type { MediaAsset } from "../../domain/types";
import { peaksCache, peaksKey } from "./peaks";
import { posterCache, posterKey } from "./posters";

/**
 * Per-asset work after import, as plain functions an import queue can call
 * from its per-file "ready" hook. Each is cached per file for the session
 * (never decoded twice), runs under its own concurrency limit (posters 2,
 * peaks 2), never blocks the UI and never rejects. The UI shows results as
 * they land; calling these is optional, since the Media tile and timeline
 * clip ask on their own when they first render.
 *
 * Sound detection happens earlier, in probeFile (adapter/probe sniffTracks),
 * because it decides whether an insert gets a linked sound clip.
 */

export interface Prepared {
  /** "none": the asset needs no work of this kind (audio has no poster, silence no peaks, or it brings its own). */
  poster: "ready" | "failed" | "none";
  peaks: "ready" | "failed" | "none";
  /** Wall time for each, from the call; 0 when cached or not needed. For the perf trace. */
  ms: { poster: number; peaks: number };
}

async function timed(key: string | null, load: (k: string) => Promise<{ state: string }>): Promise<["ready" | "failed" | "none", number]> {
  if (!key) return ["none", 0];
  const t0 = performance.now();
  const e = await load(key);
  return [e.state === "ready" ? "ready" : "failed", Math.round(performance.now() - t0)];
}

/** The poster frame for `asset`. */
export const preparePoster = (asset: MediaAsset) => timed(posterKey(asset), posterCache.load);

/** The waveform peaks for `asset`. */
export const preparePeaks = (asset: MediaAsset) => timed(peaksKey(asset), peaksCache.load);

/** Both, in parallel. Thumbnail first in importance: it's what the Media tile waits for. */
export async function prepareAsset(asset: MediaAsset): Promise<Prepared> {
  const [[poster, posterMs], [peaks, peaksMs]] = await Promise.all([preparePoster(asset), preparePeaks(asset)]);
  return { poster, peaks, ms: { poster: posterMs, peaks: peaksMs } };
}
