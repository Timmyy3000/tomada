import { assetOf } from "./clips";
import { sourceAt } from "./speed";
import type { Clip, Frames, Id, MediaAsset, Sequence } from "./types";

/*
 * Review notes: what a person wrote and drew while they watched their film (docs/review-notes.md). They lie in a file
 * beside the film, never in it. What is in that file is data, from whoever wrote it: here it is taken apart with limits,
 * and what isn't known in it stays in it. Everything that changes it is a Change, which can be done again on a newer
 * file without harm: so nothing is lost when two programs write.
 */

export const REVIEW_VERSION = 1;
/** As much as is taken of one text. */
export const MOST_TEXT = 4000;
const MOST_SAYS = 500;
const MOST_SHAPES = 200;
const MOST_POINTS = 4000;

export type ShapeKind = "pen" | "arrow" | "box";
export type ShapeColor = "red" | "yellow";
/** Points go from 0 to 1, across and down the picture. */
export interface Shape {
  kind: ShapeKind;
  color: ShapeColor;
  points: [number, number][];
}
export interface ReviewClip {
  id: Id;
  /** Its file's name, or the scene's. */
  name: string;
  /** What is in the file: its hash. */
  media: Id;
  /** From the start of the clip. */
  seconds: number;
}
export interface Settled {
  opening: number;
  at: string;
  by: "agent" | "person";
  says?: string;
  /** The review it belongs to. */
  review: number;
}
export interface ReviewNote {
  id: string;
  /** Goes up each time it is opened again. */
  opening: number;
  state: "open" | "settled";
  review: number;
  written: string;
  text: string;
  /** Absent: main. */
  version?: string;
  film_seconds: number;
  film_frame: Frames;
  film_end_seconds: number | null;
  clip: ReviewClip | null;
  file: string | null;
  file_seconds: number | null;
  shapes: Shape[];
  still: string | null;
  still_drawn: string | null;
  comments: { opening: number; at: string; text: string }[];
  settled: Settled[];
}
export interface ReviewFile {
  reviews: { number: number; finished: string }[];
  /** In order of time in the film as they were written. */
  notes: ReviewNote[];
  /** The file as it is, with what isn't known here. */
  raw: Raw;
}
type Raw = Record<string, unknown>;

export type Change =
  | { do: "add"; note: ReviewNote }
  | { do: "edit"; id: string; set: Partial<Pick<ReviewNote, "text" | "shapes" | "film_end_seconds" | "still" | "still_drawn">> }
  | { do: "remove"; id: string }
  | { do: "settle"; id: string; opening: number; by: Settled["by"]; at: string; says?: string }
  | { do: "reopen"; id: string; opening: number; at: string; text: string }
  | { do: "finish"; at: string };

export type Parsed = { kind: "ready"; file: ReviewFile } | { kind: "newer" } | { kind: "unreadable" };

const isObject = (v: unknown): v is Raw => typeof v === "object" && v !== null && !Array.isArray(v);
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const number = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const whole = (v: unknown): number => Math.max(1, Math.floor(number(v) ?? 1));
/** Text as it can be shown: no control characters but line ends, and not without end. */
const plain = (v: unknown, most = MOST_TEXT): string => (typeof v === "string" ? v.slice(0, most).replace(/\r\n?/g, "\n").replace(/[\u0000-\u0009\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, " ") : "");
const ID = /^[\w-]{1,64}$/;
/** A picture of a note: only ever a file in the notes' own folder. */
const picture = (v: unknown): string | null => (typeof v === "string" && /^stills\/[\w-]{1,80}\.jpg$/.test(v) ? v : null);

function shapeOf(v: unknown): Shape | null {
  if (!isObject(v) || (v.kind !== "pen" && v.kind !== "arrow" && v.kind !== "box")) return null;
  const points = list(v.points).slice(0, MOST_POINTS).flatMap((p): [number, number][] => {
    const [x, y] = [number(list(p)[0]), number(list(p)[1])];
    return x === null || y === null ? [] : [[Math.min(1, Math.max(0, x)), Math.min(1, Math.max(0, y))]];
  });
  return points.length < 2 ? null : { kind: v.kind, color: v.color === "yellow" ? "yellow" : "red", points };
}

function noteOf(v: unknown): ReviewNote | null {
  if (!isObject(v) || typeof v.id !== "string" || !ID.test(v.id) || number(v.film_frame) === null) return null;
  const c = v.clip;
  const clip = isObject(c) && typeof c.id === "string" && typeof c.media === "string" ? { id: c.id, name: plain(c.name, 300), media: c.media, seconds: number(c.seconds) ?? 0 } : null;
  return {
    id: v.id,
    opening: whole(v.opening),
    state: v.state === "settled" ? "settled" : "open",
    review: whole(v.review),
    written: plain(v.written, 40),
    text: plain(v.text),
    ...(typeof v.version === "string" && ID.test(v.version) ? { version: v.version } : {}),
    film_seconds: number(v.film_seconds) ?? 0,
    film_frame: Math.max(0, Math.round(number(v.film_frame)!)),
    film_end_seconds: number(v.film_end_seconds),
    clip,
    file: typeof v.file === "string" ? plain(v.file, 300) : null,
    file_seconds: number(v.file_seconds),
    shapes: list(v.shapes).slice(0, MOST_SHAPES).flatMap((s) => shapeOf(s) ?? []),
    still: picture(v.still),
    still_drawn: picture(v.still_drawn),
    comments: list(v.comments).flatMap((x) => (isObject(x) && plain(x.text).trim() ? [{ opening: whole(x.opening), at: plain(x.at, 40), text: plain(x.text) }] : [])),
    settled: list(v.settled).flatMap((x): Settled[] => (isObject(x) ? [{ opening: whole(x.opening), at: plain(x.at, 40), by: x.by === "person" ? "person" : "agent", ...(plain(x.says, MOST_SAYS).trim() ? { says: plain(x.says, MOST_SAYS).trim() } : {}), review: whole(x.review) }] : [])),
  };
}

const read = (raw: Raw): ReviewFile => ({
  raw,
  reviews: list(raw.reviews).flatMap((r) => (isObject(r) && number(r.number) !== null ? [{ number: whole(r.number), finished: plain(r.finished, 40) }] : [])),
  notes: list(raw.notes).flatMap((n) => noteOf(n) ?? []).sort((a, b) => a.film_frame - b.film_frame || a.written.localeCompare(b.written)),
});

/** For whoever finds the file without having been told of it. */
const ABOUT = "What a person wrote on their film in Tomada's Review. Only Tomada writes this file. For a note with the state \"open\" that is fixed, put a new file into the folder answers beside this one, named <id>-<opening>.json, with { \"fixed\": \"what was done, in a sentence\" }: that settles it. Times are seconds in the film; points go from 0 to 1, across and down the picture.";

/** What is in `notes.json`; null when there is none yet. */
export function parseReview(text: string | null, film: Raw = {}): Parsed {
  if (text === null) return { kind: "ready", file: read({ version: REVIEW_VERSION, about: ABOUT, film, reviews: [], notes: [] }) };
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return { kind: "unreadable" };
  }
  if (!isObject(raw) || number(raw.version) === null) return { kind: "unreadable" };
  return number(raw.version)! > REVIEW_VERSION ? { kind: "newer" } : { kind: "ready", file: read(raw) };
}

/** The file after a change. One that was done already, or that the note has gone past, changes nothing. */
export function changed(file: ReviewFile, change: Change): ReviewFile {
  const { raw } = file;
  const notes = list(raw.notes);
  const withNotes = (next: unknown[]) => read({ ...raw, notes: next });
  const onto = (id: string, f: (n: ReviewNote, was: Raw) => Raw | null) => {
    let hit = false;
    const next = notes.map((was) => {
      const n = noteOf(was);
      const to = n?.id === id ? f(n, was as Raw) : null;
      hit ||= to !== null;
      return to ?? was;
    });
    return hit ? withNotes(next) : file;
  };
  switch (change.do) {
    case "add":
      return file.notes.some((n) => n.id === change.note.id) ? file : withNotes([...notes, change.note]);
    case "edit":
      return onto(change.id, (_, was) => ({ ...was, ...change.set }));
    case "remove":
      return file.notes.some((n) => n.id === change.id) ? withNotes(notes.filter((was) => noteOf(was)?.id !== change.id)) : file;
    case "settle": {
      // An agent works on a review that was finished; a tick belongs to the one that is going on.
      const review = change.by === "agent" ? Math.max(1, file.reviews.length) : file.reviews.length + 1;
      const says = plain(change.says, MOST_SAYS).trim();
      const entry: Settled = { opening: change.opening, at: change.at, by: change.by, ...(says ? { says } : {}), review };
      return onto(change.id, (n, was) => (n.state === "open" && n.opening === change.opening ? { ...was, state: "settled", settled: [...list(was.settled), entry] } : null));
    }
    case "reopen":
      return onto(change.id, (n, was) => {
        if (n.state !== "settled" || n.opening !== change.opening) return null;
        const opening = n.opening + 1;
        return { ...was, state: "open", opening, comments: [...list(was.comments), ...(change.text.trim() ? [{ opening, at: change.at, text: change.text.trim() }] : [])] };
      });
    case "finish":
      return file.reviews.some((r) => r.finished === change.at) ? file : read({ ...raw, reviews: [...list(raw.reviews), { number: file.reviews.length + 1, finished: change.at }] });
  }
}

/* ---- what agents say ---- */

export const answerName = (n: Pick<ReviewNote, "id" | "opening">): string => `${n.id}-${n.opening}.json`;

/** What the answers settle: each only the note and the opening in its name, and only with a word on what was done. */
export function settledBy(file: ReviewFile, answers: Readonly<Record<string, string>>, at: string): Change[] {
  return file.notes.flatMap((n): Change[] => {
    const text = n.state === "open" ? answers[answerName(n)] : undefined;
    if (text === undefined) return [];
    try {
      const a: unknown = JSON.parse(text.replace(/^\uFEFF/, ""));
      const says = isObject(a) ? plain(a.fixed, MOST_SAYS).trim() : "";
      return says ? [{ do: "settle", id: n.id, opening: n.opening, by: "agent", at, says }] : [];
    } catch {
      return [];
    }
  });
}

/* ---- which are shown where ---- */

const lastSettled = (n: ReviewNote) => n.settled.at(-1);
/** Ticked off in the review that is going on: it stays in the list until that is finished. */
export const tickedNow = (file: ReviewFile, n: ReviewNote): boolean => n.state === "settled" && lastSettled(n)?.by === "person" && lastSettled(n)!.review > file.reviews.length;
/** The list of this review, in order of time. */
export const listed = (file: ReviewFile): ReviewNote[] => file.notes.filter((n) => n.state === "open" || tickedNow(file, n));
/** What agents have fixed since the last review. */
export const fixedSince = (file: ReviewFile): ReviewNote[] => file.notes.filter((n) => n.state === "settled" && lastSettled(n)?.by === "agent" && lastSettled(n)!.review >= Math.max(1, file.reviews.length));
/** The settled notes by review, the newest first. `finished` is empty for one that is still going on. */
export function pastReviews(file: ReviewFile): { number: number; finished: string; notes: ReviewNote[] }[] {
  const by = new Map<number, ReviewNote[]>();
  for (const n of file.notes) if (n.state === "settled" && !tickedNow(file, n)) by.set(lastSettled(n)?.review ?? 1, [...(by.get(lastSettled(n)?.review ?? 1) ?? []), n]);
  return [...by].sort(([a], [b]) => b - a).map(([number, notes]) => ({ number, finished: file.reviews.find((r) => r.number === number)?.finished ?? "", notes }));
}

/* ---- where a note is in the film now ---- */

const isVideo = (seq: Sequence) => {
  const shown = new Set(seq.tracks.filter((t) => t.ref.startsWith("V") && !t.hidden).map((t) => t.id));
  return (c: Clip) => shown.has(c.trackId) && !c.text;
};

/** The shot on screen: the topmost clip that fills the picture, or else the lowest one there is. */
export function shotAt(seq: Sequence, frame: Frames): Clip | null {
  const order = new Map(seq.tracks.map((t) => [t.id, Number(t.ref.slice(1))]));
  const here = seq.clips.filter(isVideo(seq)).filter((c) => frame >= c.start && frame < c.start + c.duration).sort((a, b) => order.get(b.trackId)! - order.get(a.trackId)!);
  return here.find((c) => !c.transform && !c.seeThrough && !c.clear) ?? here.at(-1) ?? null;
}

/** What a note keeps of its place. */
export function placeOf(seq: Sequence, media: readonly MediaAsset[], frame: Frames): Pick<ReviewNote, "film_seconds" | "film_frame" | "clip" | "file" | "file_seconds"> {
  const c = shotAt(seq, frame);
  const round = (s: number) => Math.round(s * 1000) / 1000;
  const at = { film_seconds: round(frame / seq.fps), film_frame: frame };
  if (!c) return { ...at, clip: null, file: null, file_seconds: null };
  const name = assetOf(media, c)?.name ?? "";
  const scene = !!c.scene;
  return { ...at, clip: { id: c.id, name, media: c.assetId, seconds: round((frame - c.start) / seq.fps) }, file: scene || !name ? null : name, file_seconds: c.still || scene ? null : round(sourceAt(c, frame - c.start) / seq.fps) };
}

export interface Place {
  frame: Frames;
  /** Of a note over a stretch of time. */
  end: Frames | null;
  /** The clip it is on now. */
  clip: Id | null;
  /**
   * `cut`: its moment isn't in its shot any more, and it stands at the nearest end. `replaced`: another file is in its
   * shot's place. `gone`: its shot isn't in the film; `unclear`: its file is there more than once, and nothing says which it is. These two have no place, and
   * `frame` is where it was.
   */
  state: "here" | "cut" | "replaced" | "gone" | "unclear";
}

/** How far into a clip it shows a moment of its file, in sequence frames; null when it doesn't. */
function into(c: Clip, moment: number): number | null {
  let [best, off] = [-1, Infinity];
  for (let i = 0; i < c.duration; i++) {
    const d = Math.abs(sourceAt(c, i) - moment);
    if (d < off) [best, off] = [i, d];
  }
  const step = c.duration > 1 ? Math.abs(sourceAt(c, 1) - sourceAt(c, 0)) : 1;
  return off <= Math.max(1, step) / 2 + 0.01 ? best : null;
}

/** Where a note is now. Worked out from the film as it is, and never written down: an undo brings a note back by itself. */
export function whereNow(n: ReviewNote, seq: Sequence, media: readonly MediaAsset[], total: Frames): Place {
  const was = Math.round(n.film_seconds * seq.fps);
  const long = n.film_end_seconds === null ? null : Math.max(1, Math.round((n.film_end_seconds - n.film_seconds) * seq.fps));
  const at = (frame: Frames, clip: Id | null, state: Place["state"]): Place => ({ frame, end: long === null || state === "gone" || state === "unclear" ? null : Math.min(total, frame + long), clip, state });
  if (!n.clip) return at(Math.min(was, Math.max(0, total - 1)), null, "here");
  const { id, media: file, name, seconds } = n.clip;
  const clips = seq.clips.filter(isVideo(seq));
  const same = clips.filter((c) => c.assetId === file);
  const offset = Math.round(seconds * seq.fps);
  // A scene's own time, and a file's: both are where the clip is in what it plays. A photo has none.
  const moment = n.file_seconds !== null ? n.file_seconds * seq.fps : null;
  const there = same.flatMap((c) => {
    const i = moment === null ? (offset < c.duration ? offset : null) : into(c, moment);
    return i === null ? [] : [{ c, i }];
  });
  const one = there.length === 1 ? there[0] : there.find(({ c }) => c.id === id);
  if (one) return at(one.c.start + one.i, one.c.id, "here");
  const old = clips.find((c) => c.id === id);
  // Its file is in the film still, but is that its shot? One that was taken out can have left another of the same file.
  if (same.length && !old) return at(was, null, "unclear");
  const named = old ?? (name ? ((all) => (all.length === 1 ? all[0] : undefined))(clips.filter((c) => assetOf(media, c)?.name === name)) : undefined);
  if (!named) return at(was, null, "gone");
  if (named.assetId !== file) return at(named.start + Math.min(offset, named.duration - 1), named.id, "replaced");
  const last = named.duration - 1;
  const nearEnd = moment === null || Math.abs(sourceAt(named, last) - moment) <= Math.abs(sourceAt(named, 0) - moment);
  return at(named.start + (nearEnd ? last : 0), named.id, "cut");
}

/** What became of its shot, in a sentence; null when nothing did. */
export const SHOT_SAYS: Record<Place["state"], string | null> = {
  here: null,
  cut: "This moment was cut from its shot",
  replaced: "This shot was replaced",
  gone: "This shot is no longer in the film",
  unclear: "It isn’t clear which shot this is now",
};

/** Where one shot goes over to the next, from 0 to the film's end. */
export function cutsOf(seq: Sequence, total: Frames): Frames[] {
  const edges = [...new Set(seq.clips.filter(isVideo(seq)).flatMap((c) => [c.start, c.start + c.duration]))].filter((f) => f > 0 && f < total).sort((a, b) => a - b);
  // ponytail: looks through all clips at each edge; a film with more cuts than can be told apart shows none
  if (edges.length > 400) return [0, total];
  return [0, ...edges.filter((f) => shotAt(seq, f - 1)?.id !== shotAt(seq, f)?.id), total];
}

/* ---- for an agent ---- */

/** A time as the app says it: minutes, seconds and the frame. */
export const clock = (f: Frames, fps: number): string => {
  const s = Math.floor(f / fps);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}.${String(Math.floor(f % fps)).padStart(2, "0")}`;
};
const drawnAs = (s: Shape): string => {
  const at = ([x, y]: [number, number]) => `${x.toFixed(2)}, ${y.toFixed(2)}`;
  if (s.kind === "arrow") return `a ${s.color} arrow from (${at(s.points[0]!)}) to (${at(s.points.at(-1)!)})`;
  const [xs, ys] = [s.points.map((p) => p[0]), s.points.map((p) => p[1])];
  return `${s.kind === "box" ? `a ${s.color} box` : `a ${s.color} pen line`} from (${at([Math.min(...xs), Math.min(...ys)])}) to (${at([Math.max(...xs), Math.max(...ys)])})`;
};
/** Each line marked as somebody's words, so that what is quoted can't pass for anything else. */
const quoted = (text: string) => text.split("\n").map((l) => `   > ${l}`).join("\n");

/** The open notes as text, with how to answer each. `folder`: the notes' own, as the system writes it. */
export function forAgent({ name, path, folder, notes, fps, places }: { name: string; path: string; folder: string; notes: readonly ReviewNote[]; fps: number; places: ReadonlyMap<string, Place> }): string {
  const sep = folder.includes("\\") ? "\\" : "/";
  const file = (rel: string) => `${folder}${sep}${rel.replaceAll("/", sep)}`;
  const items = notes.map((n, i) => {
    const p = places.get(n.id);
    const lost = p && SHOT_SAYS[p.state];
    const end = p?.end ?? null;
    const when = p && p.state !== "gone" && p.state !== "unclear" ? `${clock(p.frame, fps)}${end === null ? "" : ` to ${clock(end, fps)}`}` : `was at ${clock(Math.round(n.film_seconds * fps), fps)}`;
    const shot = n.clip ? `, clip "${p?.clip ?? n.clip.id}"${n.file ? ` (${n.file}${n.file_seconds === null ? "" : ` at ${n.file_seconds.toFixed(2)} s`})` : ""}` : "";
    return [
      `${i + 1}. ${when}${shot}${n.version ? `, in version "${n.version}"` : ""}`,
      n.text ? quoted(n.text) : "   Only a drawing, no words.",
      ...n.comments.map((c) => `   Opened again, because:\n${quoted(c.text)}`),
      ...(lost ? [`   ${lost}.`] : []),
      ...(n.shapes.length ? [`   Drawn: ${n.shapes.slice(0, 6).map(drawnAs).join("; ")}.`] : []),
      ...(n.still_drawn ?? n.still ? [`   Picture: ${file((n.still_drawn ?? n.still)!)}`] : []),
      `   Answer: ${file(`answers/${answerName(n)}`)}`,
    ].join("\n");
  });
  return [
    `Review notes on the film "${name}": ${notes.length} open.`,
    `Film: ${path}`,
    `All of it: ${file("notes.json")} (read it, don't change it)`,
    "",
    "Times are minutes:seconds.frame in the film. Places in the picture go from 0 to 1, across and down.",
    `When a note is fixed, write one new file with the name given under "Answer", with this in it:`,
    `{ "fixed": "what you did, in a sentence" }`,
    "That settles the note. Leave out the file for what isn't fixed.",
    "",
    items.join("\n\n"),
    "",
  ].join("\n");
}
