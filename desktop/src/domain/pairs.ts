import type { EditOp } from "./edits";
import type { Clip, Id, Sequence } from "./types";

/* A picture and its sound: whether what is selected can be separated, or linked. Neither moves a clip. */

export type PairPlan = { linked: boolean; /** The clips, the picture first. */ ids: Id[]; op: EditOp };

/** Whether it is on a picture track. */
const isPicture = (seq: Sequence, c: Clip) => seq.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V") ?? false;

/** Separates every pair among `ids`; without one, links a picture and a sound. Null when it is neither. */
export function pairPlan(seq: Sequence, ids: readonly Id[]): PairPlan | null {
  const chosen = seq.clips.filter((c) => ids.includes(c.id));
  const first = (clips: Clip[]) => [...clips].sort((a, b) => Number(isPicture(seq, b)) - Number(isPicture(seq, a))).map((c) => c.id);
  const pairs = [...new Set(chosen.flatMap((c) => c.linkId ?? []))].map((link) => first(seq.clips.filter((c) => c.linkId === link))).filter((p) => p.length > 1);
  if (pairs.length) {
    const ops = pairs.map((clipIds): EditOp => ({ type: "link", clipIds, linked: false }));
    return { linked: false, ids: pairs.flat(), op: ops.length === 1 ? ops[0]! : { type: "batch", ops } };
  }
  if (chosen.length !== 2 || isPicture(seq, chosen[0]!) === isPicture(seq, chosen[1]!)) return null;
  const clipIds = first(chosen);
  return { linked: true, ids: clipIds, op: { type: "link", clipIds, linked: true } };
}

/** What each linked clip is linked to, in words, by its id. */
export function linkWords(seq: Sequence): Map<Id, string> {
  const by = new Map<Id, Clip[]>();
  for (const c of seq.clips) if (c.linkId !== undefined) by.set(c.linkId, [...(by.get(c.linkId) ?? []), c]);
  const words = new Map<Id, string>();
  for (const clips of by.values()) {
    const two = clips.length === 2 && isPicture(seq, clips[0]!) !== isPicture(seq, clips[1]!);
    if (clips.length > 1) for (const c of clips) words.set(c.id, two ? (isPicture(seq, c) ? "linked to its sound" : "linked to its picture") : clips.length === 2 ? "linked to another clip" : `linked to ${clips.length - 1} other clips`);
  }
  return words;
}
