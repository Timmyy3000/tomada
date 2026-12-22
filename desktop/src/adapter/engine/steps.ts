/*
 * What Undo, Redo and "Bring back what you undid" cover: the steps since the project was opened in the app, whoever
 * made them. The engine keeps every step for good; this says which of them the app takes back, and which wait to come
 * back. Read from the engine's own rows (history_list), or kept up step by step as this client commits.
 */

/** A revision, as history_list gives it. */
export interface Row {
  revision: number;
  parent: number | null;
  kind: "edit" | "undo" | "redo" | (string & {});
  undoes?: number | null;
  label?: string | null;
  author?: string | null;
  batch_id?: string | null;
}

export interface Step {
  /** The edit first made: an undo's redo makes the same one again. */
  root: number;
  label?: string;
  /** Made by someone else than this app. */
  agent: boolean;
}

export interface Visit {
  /** The project as it was when it was opened: Undo goes no further back. */
  readonly floor: number;
  /** The newest revision counted in. Behind the project's own: someone else has edited it. */
  tip: number;
  done: Step[];
  /** Taken back, the last one last: Redo makes it again. */
  undone: Step[];
  /** What waited for Redo when a new edit was made, the newest last. */
  lost: Step[][];
}

/** What this app's commits say of themselves in their batch id, which the engine keeps. */
const ASIDE = "aside-";
const AGAIN = "again-";
const BACK = "back-";
export const batchId = {
  /** A setting of a track with nothing on it: Redo goes on after it. */
  aside: (id: string) => ASIDE + id,
  /** A step made again past such a setting, where the engine's own redo has ended. */
  again: (id: string) => AGAIN + id,
  /** Steps brought back after a new edit. */
  back: (id: string) => BACK + id,
};

export const visitFrom = (floor: number): Visit => ({ floor, tip: floor, done: [], undone: [], lost: [] });

/** Counts in the next revision. */
export function count(v: Visit, row: Row): void {
  v.tip = row.revision;
  if (row.kind === "undo") {
    // Nothing of this visit left: another client went further back.
    v.undone.push(v.done.pop() ?? { root: row.undoes ?? row.revision, agent: false });
    return;
  }
  const made: Step = { root: row.revision, ...(row.label ? { label: row.label } : {}), agent: !!row.author && !row.author.startsWith("tomada-desktop") };
  const id = row.batch_id ?? "";
  if (row.kind === "redo" || id.startsWith(AGAIN)) {
    v.done.push(v.undone.pop() ?? made);
    return;
  }
  v.done.push(made);
  if (id.startsWith(ASIDE)) return;
  if (id.startsWith(BACK)) made.agent = v.lost.pop()?.some((s) => s.agent) ?? false;
  if (v.undone.length) v.lost.push(v.undone);
  v.undone = [];
}

/** The visit as the engine's rows tell it, up to `tip`. */
export function visitOf(floor: number, tip: number, rows: readonly Row[]): Visit {
  const byId = new Map(rows.map((r) => [r.revision, r]));
  const path: Row[] = [];
  for (let r = byId.get(tip); r && r.revision > floor; r = r.parent === null ? undefined : byId.get(r.parent)) path.push(r);
  const v = visitFrom(floor);
  for (const r of path.reverse()) count(v, r);
  v.tip = tip;
  return v;
}
