import type { EditResult } from "../adapter/client";
import type { Sequence } from "../domain/types";

/** From this many things on, an undo of one's own says what it took away too. */
const A_LOT = 5;
const some = (n: number, one: string, more: string) => (n ? [`${n} ${n === 1 ? one : more}`] : []);

/**
 * What an undo took away, in words, when it was someone else's step or a large one: "Took back 'voice, music and
 * effects': 68 sound clips." Null for a small step of one's own.
 */
export function tookBack(before: Sequence, r: Pick<EditResult, "sequence" | "undone">): string | null {
  const after = r.sequence;
  const gone = <T extends { id: string }>(was: readonly T[] = [], is: readonly T[] = []) => {
    const left = new Set(is.map((x) => x.id));
    return was.filter((x) => !left.has(x.id));
  };
  const sound = new Set(before.tracks.filter((t) => t.ref.startsWith("A")).map((t) => t.id));
  const clips = gone(before.clips, after.clips);
  const cues = gone(before.captions?.cues, after.captions?.cues);
  const layers = r.undone?.layers ?? 0;
  const total = clips.length + layers + cues.length;
  if (!r.undone?.agent && total < A_LOT) return null;
  const heard = clips.filter((c) => sound.has(c.trackId)).length;
  const what = [...some(clips.length - heard, "video clip", "video clips"), ...some(heard, "sound clip", "sound clips"), ...some(layers, "text or graphic", "texts and graphics"), ...some(cues.length, "caption", "captions")];
  const name = r.undone?.label ? `\u201c${r.undone.label}\u201d` : r.undone?.agent ? "the agent’s step" : "a step";
  return `Took back ${name}${what.length ? `: ${what.join(", ")}` : ""}.`;
}

/** What bringing back a step that went back did: the film is as it was then, not as it is with one more edit. */
export function wentBackText({ to, tookOut, then = 0 }: NonNullable<EditResult["wentBack"]>): string {
  return [
    `Went back to ${to}${then ? `, then brought back ${then === 1 ? "1 edit" : `${then} edits`}` : ""}.`,
    ...(tookOut ? ["Later edits were taken out."] : []),
    ...(then ? ["It takes two Undos to take this back."] : []),
  ].join(" ");
}
