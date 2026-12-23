/*
 * What Undo, Redo and "Bring back what you undid" cover: the steps since the project was opened in the app, whoever
 * made them. The engine keeps every step for good, and what is done, undone and lost is always read from its rows
 * (history_list, and this client's own commits as they are answered). Only where the project was opened is remembered:
 * bookkeeping beside the history would drift from it.
 */

import { PERSON } from "../../domain/history";

/** A revision, as history_list gives it. */
export interface Row {
  revision: number;
  parent?: number | null;
  kind: "edit" | "undo" | "redo" | (string & {});
  /** For an undo: the edit or redo it took back. */
  undoes?: number | null;
  label?: string | null;
  author?: string | null;
  batch_id?: string | null;
  state_hash?: string;
  /** The step this one made everything as it was at (edit_undo with `to`). */
  restores?: number;
}

export interface Step {
  /** The edit first made: an undo's redo makes the same one again. */
  root: number;
  /** The revision that made it, the last time. */
  at: number;
  label?: string;
  /** Made by someone else than the person: an agent, the app's own too. */
  agent: boolean;
  /** It went back to this step. Only the engine can make such a step, so it is made again by going there again. */
  restores?: number;
}

/** What waited for Redo when an edit ended it. */
export interface Lost {
  /** The edit that ended it: no two groups have the same. */
  by: number;
  steps: Step[];
}

export interface Steps {
  /** Since the opening, the newest last: what Undo takes back. */
  done: Step[];
  /** Taken back, the last one last: Redo makes it again. Also from before the opening: it only brings work back. */
  undone: Step[];
  lost: Lost[];
}

/** This client's name to the engine. Its other engines have longer ones: the agent's is not the person. */
export { PERSON };

/** What this app's commits say of themselves in their batch id, which the engine keeps. */
export const batchId = {
  /** A setting of a track with nothing on it: Redo goes on after it. */
  aside: (id: string) => `aside-${id}`,
  /** The step `root` made again past such a setting, where the engine's own redo has ended; steps after it would have changed nothing. */
  again: (root: number, id: string) => `again-${root}-${id}`,
  /** The group an edit had put out of reach, brought back: all of it, or its first `n` steps. */
  back: (by: number, id: string, n?: number) => `back-${by}${n === undefined ? "" : `.${n}`}-${id}`,
};

/** The steps up to `head`, or null when `rows` don't go back from it to where the project was opened. */
export function stepsOf(floor: number, head: number, rows: ReadonlyMap<number, Row>): Steps | null {
  const path: Row[] = [];
  let at: number | null | undefined = head;
  for (let r = rows.get(head); r; r = at == null ? undefined : rows.get(at)) {
    path.push(r);
    at = r.parent;
  }
  // The rows ended on one that isn't known, above the opening.
  if (at != null && at > floor) return null;

  const done: Step[] = [];
  const undone: Step[] = [];
  let lost: Lost[] = [];
  for (const row of path.reverse()) {
    const id = row.batch_id ?? "";
    const label = row.label || (row.restores === undefined ? "" : "Go back");
    const made: Step = { root: row.revision, at: row.revision, ...(label ? { label } : {}), agent: !!row.author && row.author !== PERSON, ...(row.restores === undefined ? {} : { restores: row.restores }) };
    if (row.kind === "undo") {
      const i = done.findLastIndex((s) => s.at === row.undoes);
      // Not among the rows known: it was made before the opening, and another client took it back.
      undone.push(i < 0 ? { root: row.undoes ?? row.revision, at: row.undoes ?? row.revision, agent: false } : done.splice(i, 1)[0]!);
    } else if (row.kind === "redo" || id.startsWith("again-")) {
      const root = Number(/^again-(\d+)-/.exec(id)?.[1]);
      const i = undone.findLastIndex((s) => s.root === root);
      done.push({ ...((i < 0 ? undone.pop() : undone.splice(i)[0]) ?? made), at: row.revision });
    } else if (row.kind === "edit") {
      const back = /^back-(\d+)(?:\.(\d+))?-/.exec(id);
      if (back) {
        const group = lost.find((g) => g.by === Number(back[1]));
        made.agent = !!group?.steps.some((s) => s.agent);
        // The first ones made are the last in it.
        const left = group && back[2] ? group.steps.slice(0, -Number(back[2])) : [];
        lost = lost.flatMap((g) => (g !== group ? [g] : left.length ? [{ ...g, steps: left }] : []));
      }
      done.push(made);
      if (id.startsWith("aside-") || !undone.length) continue;
      lost.push({ by: row.revision, steps: undone.splice(0) });
    }
  }
  return { done: done.filter((s) => s.at > floor), undone, lost };
}
