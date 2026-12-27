import type { ChatMessage } from "./types";

/*
 * The film's history as the History panel reads it. The engine keeps every step for good and only ever adds one, so
 * what is in the film now, what was undone and what going somewhere would change are all worked out from its rows.
 */

/** One step, as the engine lists it. `id` is its revision. */
export interface HistoryRow {
  id: number;
  /** The step before it. Absent for the first, which made the project. */
  parent?: number;
  kind: "create" | "edit" | "undo" | "redo" | (string & {});
  /** An undo's edit, a redo's undo, or the step an edit made everything as it was at. */
  of?: number;
  /** What the version of the film is called that this step made it like. */
  like?: string;
  label?: string;
  author?: string;
  /** When, in ms. Older projects don't say. */
  at?: number;
  /** What it did, for a step without a label. */
  changes?: Record<string, { added?: number; removed?: number; changed?: number } | string[]>;
}

/** Some steps, the newest first, and what to ask for the ones before them. */
export interface HistoryPage {
  rows: HistoryRow[];
  next?: number;
}

export type Rows = ReadonlyMap<number, HistoryRow>;

/** Whose step it is. `agent` is one Tomada has no mark for. */
export type Who = "you" | "claude" | "codex" | "agent";

/** This app's name to the engine for the person's own edits. An agent's in the app is longer. */
export const PERSON = "tomada-desktop";

export function whoOf(author: string | undefined): Who {
  if (!author || author === PERSON) return "you";
  return /claude/i.test(author) ? "claude" : /codex/i.test(author) ? "codex" : "agent";
}
const WHO: Record<Who, string> = { you: "You", claude: "Claude Code", codex: "Codex", agent: "An agent" };
/** For people: an agent Tomada has no name for is called what it calls itself. */
export const whoName = (row: Pick<HistoryRow, "author">): string => {
  const who = whoOf(row.author);
  return who === "agent" && !row.author!.startsWith(PERSON) ? row.author! : WHO[who];
};

/**
 * The edits that make the film what it was right after step `from`, and the step where the rows known end (null when
 * they go back to the project's start). An undo is as before the edit it took back, a redo as before that undo, and a
 * step that went back is as the step it went to: so each points to the next one down.
 */
export function inFilm(rows: Pick<Rows, "get">, from: number | undefined): { edits: Set<number>; unknown: number | null } {
  const edits = new Set<number>();
  let at = from;
  while (at !== undefined) {
    const row = rows.get(at);
    if (!row) return { edits, unknown: at };
    if (row.kind === "edit") {
      edits.add(row.id);
      at = row.of ?? row.parent;
    } else if (row.kind === "undo" || row.kind === "redo") {
      const answered = row.of === undefined ? undefined : rows.get(row.of);
      if (!answered) return { edits, unknown: row.of ?? null };
      at = answered.parent;
    } else at = row.parent;
  }
  return { edits, unknown: null };
}

/** The app's names for its own edits are what Undo would take back ("Delete street.mov"): as things done. */
const DONE: Record<string, string> = {
  Add: "Added", Apply: "Applied", Bring: "Brought", Change: "Changed", Clear: "Cleared", Correct: "Corrected", Delete: "Deleted", Hide: "Hid", Import: "Imported", Lock: "Locked", Make: "Made", Move: "Moved",
  Mute: "Muted", Place: "Placed", Remove: "Removed", Reset: "Reset", Resize: "Resized", Rename: "Renamed", Set: "Set", Show: "Showed", Slip: "Slipped", Solo: "Soloed", Split: "Split", Trim: "Trimmed", Turn: "Turned", Unlock: "Unlocked", Unmute: "Unmuted",
};
const done = (label: string) => label.replace(/^\w+/, (verb) => DONE[verb] ?? verb);

const THINGS: Record<string, [one: string, more: string]> = {
  video_clips: ["video clip", "video clips"],
  audio_clips: ["sound clip", "sound clips"],
  layers: ["text or graphic", "texts and graphics"],
  cues: ["caption", "captions"],
  transitions: ["transition", "transitions"],
};
/** What a step without a label did, in words: "Added 3 video clips, removed 1 caption". */
function didWhat(changes: HistoryRow["changes"]): string {
  const said = (["added", "removed", "changed"] as const).flatMap((did) =>
    Object.entries(THINGS).flatMap(([key, [one, more]]) => {
      const c = changes?.[key];
      const n = c && !Array.isArray(c) ? (c[did] ?? 0) : 0;
      return n ? [`${did} ${n} ${n === 1 ? one : more}`] : [];
    }),
  );
  const all = said.join(", ") || (changes?.other ? "changed settings of the film" : "changed the film");
  return all.charAt(0).toUpperCase() + all.slice(1);
}

/** What a row says of itself. `named` is what the step it went back to is called, when that is known. */
export function rowName(row: HistoryRow, named?: string): string {
  if (row.kind === "create") return "Project created";
  if (row.like !== undefined) return `Made like “${row.like}”`;
  if (row.of !== undefined) return row.of === 0 ? "Went back to the start" : named ? `Went back to “${named}”` : "Went back to an earlier step";
  if (!row.label) return didWhat(row.changes);
  return whoOf(row.author) === "you" ? done(row.label) : row.label;
}

/** A line of the list: one step, or several that belong together, the newest first. */
export interface HistoryLine {
  key: string;
  name: string;
  rows: HistoryRow[];
}

/** Agent's steps this far apart (ms) are of different requests, where nothing says which they were for. */
const PAUSE = 10 * 60_000;

/** The person's words behind each step an agent made for a chat of this session, by step. */
export function requestsOf(chats: readonly { messages: readonly ChatMessage[] }[]): Map<number, { id: string; text: string }> {
  const requests = new Map<number, { id: string; text: string }>();
  for (const { messages } of chats) {
    let text = "";
    for (const m of messages) {
      if (m.role === "user") text = m.text.trim().replace(/\s+/g, " ");
      for (const id of m.activity?.landed ?? []) requests.set(id, { id: m.id, text });
    }
  }
  return requests;
}

/**
 * The list, the newest first. An agent's steps for one request are one line, by the request's own words where this
 * session has its chat; else what the same agent did without a longer pause, by its newest step. So is the same edit
 * by hand again and again. Undos and redos have no line: they show in what is in the film.
 */
export function linesOf(rows: readonly HistoryRow[], requests: ReadonlyMap<number, { id: string; text: string }> = new Map()): HistoryLine[] {
  const lines: HistoryLine[] = [];
  for (const row of rows) {
    if (row.kind !== "edit" && row.kind !== "create") continue;
    const line = lines.at(-1);
    const above = line?.rows.at(-1);
    if (line && above && belong(above, row)) line.rows.push(row);
    else lines.push({ key: `s${row.id}`, name: "", rows: [row] });
  }
  for (const line of lines) {
    // By its oldest step: that stays the same while new ones come in, so an open line stays open.
    line.key = `s${line.rows.at(-1)!.id}`;
    line.name = requests.get(line.rows[0]!.id)?.text || rowName(line.rows[0]!);
  }
  for (const line of lines) {
    const to = line.rows[0]!.of;
    if (to === undefined || line.rows[0]!.like !== undefined) continue;
    const there = lines.find((l) => l.rows.some((r) => r.id === to));
    line.name = rowName(line.rows[0]!, there && (there.rows[0]!.id === to ? there.name : rowName(there.rows.find((r) => r.id === to)!)));
  }
  return lines;

  function belong(a: HistoryRow, b: HistoryRow): boolean {
    if (a.kind !== "edit" || b.kind !== "edit" || a.of !== undefined || b.of !== undefined || a.author !== b.author) return false;
    if (whoOf(a.author) === "you") return !!a.label && a.label === b.label;
    const [one, other] = [requests.get(a.id), requests.get(b.id)];
    if (one || other) return one?.id === other?.id;
    return a.at === undefined || b.at === undefined ? a.at === b.at : a.at - b.at <= PAUSE;
  }
}

/** What going to a step changes: the edits it takes out of the film and those it brings back. Null when too little is known. */
export interface Difference {
  out: HistoryRow[];
  back: HistoryRow[];
}
export function difference(rows: Rows, head: number, to: number): Difference | null {
  const [now, then] = [inFilm(rows, head), inFilm(rows, to)];
  // Where the rows known end the two must meet, or what is further down could differ too.
  if (now.unknown !== then.unknown) return null;
  const real = (ids: Set<number>, not: Set<number>) => [...ids].filter((id) => !not.has(id)).map((id) => rows.get(id)!).filter((r) => r.of === undefined);
  return { out: real(now.edits, then.edits), back: real(then.edits, now.edits) };
}

const edits = (n: number) => (n === 1 ? "1 edit" : `${n.toLocaleString("en-US")} edits`);
/** The same in words, for the foot of the panel: what happens, and what to know about it. */
export function inWords(d: Difference | null): [string, string] {
  if (!d) return ["Makes the film as it was then", "Everything since stays in this list."];
  const mine = d.out.filter((r) => whoOf(r.author) === "you").length;
  const agents = [...new Set(d.out.filter((r) => whoOf(r.author) !== "you").map(whoName))].join(" and ");
  const whose = !agents ? (mine === 1 ? "Yours" : "All yours") : mine ? `${mine} of yours, ${d.out.length - mine} by ${agents}` : `By ${agents}`;
  const what = [...(d.out.length ? [`takes out ${edits(d.out.length)}`] : []), ...(d.back.length ? [`brings back ${edits(d.back.length)}`] : [])].join(", ");
  if (!what) return ["Changes nothing", "The film is like that already."];
  return [what.charAt(0).toUpperCase() + what.slice(1), d.out.length ? `${whose}. They stay in this list.` : "Everything else stays as it is."];
}
