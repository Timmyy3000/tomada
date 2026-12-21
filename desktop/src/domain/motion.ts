import type { EditOp } from "./edits";
import { baseValue, clamp, keyframesOf } from "./properties";
import type { Clip, Keyframe } from "./types";

/*
 * Motion presets (17E). A preset is not an engine op: it is keyframe ops in one edit, so one undo step, and the
 * app chooses its numbers (docs/effects-keyframes-transitions.md, "Zoom in and other motion presets"). Only Zoom in
 * is worked out; the other tiles stay "Coming soon".
 */

/** How much Zoom in grows the picture: the worked example's 30% → 38%, ending at the clip's own scale. */
const ZOOM = 1.25;
/** It starts a moment in (0.2 s) and runs 4 s, or what the clip leaves of that. */
const LEAD_S = 0.2;
const RUN_S = 4;
const SCALE = { property: "scale" } as const;

/**
 * Zoom in on a clip: two Scale keys, from a quarter smaller up to the clip's own scale, the second Smooth.
 * On the worked 6 s clip at 38% that is 30% at 0.2 s and 38% at 4.2 s. Null when the clip is too short for two keys.
 */
export function zoomIn(c: Clip, fps: number): Keyframe[] | null {
  const lead = Math.round(LEAD_S * fps);
  const run = Math.min(Math.round(RUN_S * fps), c.duration - 1 - 2 * lead);
  if (run < 1) return null;
  const end = baseValue(c, SCALE);
  return [
    { at: lead, value: clamp(SCALE, Math.round(end / ZOOM)), ease: "linear" },
    { at: lead + run, value: end, ease: "smooth" },
  ];
}

/** The keys Zoom in would replace: its Scale keys. Other properties are never touched. */
export const replacedBy = (c: Clip) => keyframesOf(c, SCALE).length;

/** The preset as one edit: clear Scale only after "Replace keyframes", then its keys. */
export const zoomInEdit = (c: Clip, keys: Keyframe[]): EditOp => ({
  type: "batch",
  ops: [
    ...(replacedBy(c) ? [{ type: "clearKeyframes" as const, clipId: c.id, target: SCALE }] : []),
    ...keys.map((k) => ({ type: "keyframe" as const, clipId: c.id, target: SCALE, at: k.at, set: { value: k.value, ease: k.ease } })),
  ],
});
