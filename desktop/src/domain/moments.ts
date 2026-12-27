import type { Layer } from "./layers";
import type { Frames, Id, Sequence } from "./types";

/** A name for a time of the film, which keys and layers can hang on (docs/moments.md of the engine). */
export interface Moment {
  /** Its name. */
  id: Id;
  at: Frames;
  /** What it goes along with, as "the word “go” in voice.wav"; absent when it follows nothing. */
  follows?: string;
  /** The clip it goes along with. */
  clip?: Id;
  /** What it followed isn't found any more: it stays where it was. */
  lost?: true;
  /** It is looked for again once a new file has been listened to. */
  waits?: true;
}

/** A time that hangs on a moment. */
export interface Hangs {
  at: Frames;
  moment: Id;
}

/** What a moment is, said in full. */
export function momentSays({ id, follows, lost, waits }: Moment): string {
  if (!lost) return follows ? `${id}: follows ${follows}` : `${id}: a time in the film`;
  return `“${id}” has lost ${follows ?? "what it followed"}, so it stays here. ${waits ? "Ask the chat to listen to the new file." : "Ask the chat to put it on another word or time."}`;
}

/** Those at this time that a hand can move: what follows a word or a clip goes only with that. */
export const freeAt = (moments: readonly Moment[] | undefined, at: Frames): Id[] => (moments ?? []).filter((m) => m.at === at && !m.follows).map((m) => m.id);

/** A layer once the moments `ids`, `by` later, are at `at`: the edge that hangs on one goes along, and an end that hangs nowhere with its start. */
export function carried(l: Layer, ids: readonly Id[], at: Frames, by: Frames): Layer {
  const [starts, ends] = [!!l.startsOn && ids.includes(l.startsOn.moment), !!l.endsOn && ids.includes(l.endsOn.moment)];
  if (!by || (!starts && !ends)) return l;
  const start = starts ? Math.max(0, l.start + by) : l.start;
  const end = ends ? at + l.endsOn!.by : l.endsOn ? l.end : l.end + by;
  // Its end would be before its start: then it keeps its length.
  return { ...l, start, end: end > start ? end : start + l.end - l.start };
}

/** The moments with `ids` at another time, in order of time. */
export const movedMoments = (moments: readonly Moment[], ids: readonly Id[], at: Frames): Moment[] => moments.map((m) => (ids.includes(m.id) ? { ...m, at } : m)).sort((a, b) => a.at - b.at);

/** Those of `ids` that are lost, as one sentence; null when none is. */
export function lostSays(moments: readonly Moment[] | undefined, ids: readonly Id[]): string | null {
  const lost = (moments ?? []).filter((m) => m.lost && ids.includes(m.id));
  return lost.length ? lost.map(momentSays).join(" ") : null;
}

/** The moments a layer hangs on, with its start or with keys. */
export const momentsOn = (l: Layer): Id[] => [...new Set([...(l.startsOn ? [l.startsOn.moment] : []), ...(l.endsOn ? [l.endsOn.moment] : []), ...(l.tied ?? []).map((t) => t.moment)])];

export const isLost = (seq: Pick<Sequence, "moments">, id: Id): boolean => !!seq.moments?.find((m) => m.id === id)?.lost;
