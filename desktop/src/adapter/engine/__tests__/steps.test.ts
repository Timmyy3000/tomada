import { expect, it } from "vitest";
import { batchId, visitOf, type Row } from "../steps";

const row = (revision: number, kind: string, more: Partial<Row> = {}): Row => ({ revision, parent: revision ? revision - 1 : null, kind, author: "tomada-desktop", ...more });
const agent = { author: "an agent" };
const roots = (v: ReturnType<typeof visitOf>) => ({ done: v.done.map((s) => s.root), undone: v.undone.map((s) => s.root), lost: v.lost.map((g) => g.map((s) => s.root)) });

it("takes nothing in from before the project was opened, whoever undid it", () => {
  const rows = [row(0, "edit"), row(1, "edit", agent), row(2, "edit", agent), row(3, "edit"), row(4, "undo", { undoes: 3 })];
  expect(roots(visitOf(2, 4, rows))).toEqual({ done: [], undone: [3], lost: [] });
  // Another client goes further back: what it took away can be made again.
  expect(roots(visitOf(2, 5, [...rows, row(5, "undo", { undoes: 2, ...agent })]))).toEqual({ done: [], undone: [3, 2], lost: [] });
});

it("knows a step made again as the one first made, and whose it was", () => {
  const rows = [row(0, "edit"), row(1, "edit", { ...agent, label: "Sound" }), row(2, "undo", { undoes: 1 }), row(3, "redo", { undoes: 2 }), row(4, "undo", { undoes: 3 }), row(5, "edit", { batch_id: batchId.again("x") })];
  expect(visitOf(0, 5, rows).done).toEqual([{ root: 1, label: "Sound", agent: true }]);
});

it("keeps Redo past a setting of an empty track, and keeps what any other edit put out of its reach", () => {
  const rows = [row(0, "edit"), row(1, "edit", agent), row(2, "undo", { undoes: 1 }), row(3, "edit", { batch_id: batchId.aside("x") })];
  expect(roots(visitOf(0, 3, rows))).toEqual({ done: [3], undone: [1], lost: [] });
  const more = [...rows, row(4, "edit")];
  expect(roots(visitOf(0, 4, more))).toEqual({ done: [3, 4], undone: [], lost: [[1]] });
  expect(roots(visitOf(0, 5, [...more, row(5, "edit", { batch_id: batchId.back("x") })]))).toEqual({ done: [3, 4, 5], undone: [], lost: [] });
});

it("follows the branch, not what other branches hold", () => {
  const rows = [row(0, "edit"), row(1, "edit"), { ...row(2, "edit"), parent: 0 }, { ...row(3, "edit"), parent: 1 }];
  expect(roots(visitOf(0, 3, rows)).done).toEqual([1, 3]);
});
