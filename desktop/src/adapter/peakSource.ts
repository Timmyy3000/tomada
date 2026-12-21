import type { Peaks } from "../features/media/peaks";

/**
 * Waveform levels the engine reads for a media file (contract 0.26 media_peaks), by the URL the UI plays it from.
 * A URL with no entry is decoded in the UI (the demo, a browser without the engine).
 */
export const enginePeaks = new Map<string, () => Promise<Peaks>>();
