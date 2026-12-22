import type { Frames } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { sourceRange } from "./playback";

/**
 * Add the Source's marked range (the whole file without marks) at the timeline playhead: Add, or `,` (0045).
 * Starts from V1 / A1 and takes the nearest free track, creating one if needed: never stacks. A refusal is said
 * in the action status, like every other edit (decision 0037).
 */
export async function addFromSource(s: EditorStore) {
  const asset = s.playTarget === "source" && s.source ? s.project?.media.find((m) => m.id === s.source!.assetId) : undefined;
  if (!asset || !s.source) return;
  const range = sourceRange(s.source.markIn, s.source.markOut, asset.duration);
  if (await s.insertMedia(asset.id, { start: s.frame, sourceIn: range.start, duration: range.end - range.start })) s.backToTimeline();
}

/** Set an in or out mark; a mark that would invert the range clears the other one. */
export function markAt(s: EditorStore, edge: "in" | "out", f: Frames) {
  const src = s.source;
  if (!src) return;
  if (edge === "in") s.setSource({ markIn: f, ...(src.markOut !== null && src.markOut <= f ? { markOut: null } : {}) });
  else s.setSource({ markOut: f, ...(src.markIn !== null && src.markIn >= f ? { markIn: null } : {}) });
}
