import { expect, it } from "vitest";
import { batchId, nextRedo, stepsOf, type Row } from "../steps";

const row = (revision: number, kind: string, more: Partial<Row> = {}): Row => ({ revision, parent: revision ? revision - 1 : null, kind, author: "tomada-desktop", ...more });
const agent = { author: "an agent" };
const made = row(0, "create");
const at = (floor: number, rows: Row[], head = rows.at(-1)!.revision) => stepsOf(floor, head, new Map(rows.map((r) => [r.revision, r])));
const roots = (s: ReturnType<typeof stepsOf>) => s && { done: s.done.map((x) => x.root), undone: s.undone.map((x) => x.root), lost: s.lost.map((g) => [g.by, ...g.steps.map((x) => x.root)]) };

it("takes nothing back from before the opening, and keeps what is undone and lost from there", () => {
  const rows = [made, row(1, "edit", agent), row(2, "edit"), row(3, "undo", { undoes: 2 }), row(4, "edit"), row(5, "undo", { undoes: 4 }), row(6, "undo", { undoes: 1 })];
  expect(roots(at(6, rows))).toEqual({ done: [], undone: [4, 1], lost: [[4, 2]] });
  expect(roots(at(3, rows))).toEqual({ done: [], undone: [4, 1], lost: [[4, 2]] });
});

it("knows a step made again as the one first made, whose it was, and that the app's own agent isn't the person", () => {
  const rows = [made, row(1, "edit", { author: "tomada-desktop-agent", label: "Sound" }), row(2, "undo", { undoes: 1 }), row(3, "redo", { undoes: 2 }), row(4, "undo", { undoes: 3 }), row(5, "edit", { batch_id: batchId.again(1, "x") })];
  expect(at(0, rows)!.done).toEqual([{ root: 1, at: 5, label: "Sound", agent: true }]);
});

it("keeps Redo past a setting of an empty track, and brings back exactly the group it says", () => {
  const rows = [made, row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "edit", { batch_id: batchId.aside("x") })];
  expect(roots(at(0, rows))).toEqual({ done: [3], undone: [1], lost: [] });
  rows.push(row(4, "edit"), row(5, "undo", { undoes: 4 }), row(6, "edit"));
  expect(roots(at(0, rows))).toEqual({ done: [3, 6], undone: [], lost: [[4, 1], [6, 4]] });
  // The later group didn't fit: the earlier one is what came back.
  rows.push(row(7, "edit", { batch_id: batchId.back(4, "x") }));
  expect(roots(at(0, rows))).toEqual({ done: [3, 6, 7], undone: [], lost: [[6, 4]] });
});

it("passes over what would have changed nothing when an earlier step is made again", () => {
  const rows = [made, row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "edit", { batch_id: batchId.aside("x") }), row(4, "undo", { undoes: 3 }), row(5, "edit", { batch_id: batchId.aside("y") })];
  expect(roots(at(0, rows))).toEqual({ done: [5], undone: [1, 3], lost: [] });
  rows.push(row(6, "edit", { batch_id: batchId.again(1, "x") }));
  expect(roots(at(0, rows))).toEqual({ done: [5, 1], undone: [], lost: [] });
});

it("says so when it doesn't know the way back to the opening, and follows one branch", () => {
  expect(at(1, [row(5, "edit")])).toBeNull();
  expect(roots(at(4, [row(5, "edit")]))).toEqual({ done: [5], undone: [], lost: [] });
  expect(roots(at(0, [made, row(1, "edit"), { ...row(2, "edit"), parent: 0 }, { ...row(3, "edit"), parent: 1 }]))!.done).toEqual([1, 3]);
});

it("knows a step that went back, and what is left of a group brought back in two parts", () => {
  const rows = [made, row(1, "edit", { label: "A" }), row(2, "edit", { restores: 0 }), row(3, "edit", { label: "C" }), row(4, "undo", { undoes: 3 }), row(5, "undo", { undoes: 2 }), row(6, "edit", { label: "D" })];
  expect(at(0, rows)!.lost).toEqual([{ by: 6, steps: [{ root: 3, at: 3, label: "C", agent: false }, { root: 2, at: 2, label: "Go back", agent: false, restores: 0 }] }]);
  rows.push(row(7, "edit", { batch_id: batchId.back(6, "x", 1), restores: 0 }));
  expect(roots(at(0, rows))).toEqual({ done: [1, 6, 7], undone: [], lost: [[6, 3]] });
  rows.push(row(8, "edit", { batch_id: batchId.back(6, "y") }));
  expect(roots(at(0, rows))).toEqual({ done: [1, 6, 7, 8], undone: [], lost: [] });
});

it("counts nothing as undone or lost that a step gone back to has in it", () => {
  // Two edits undone, then back to the second, which has both.
  const both = [made, row(1, "edit"), row(2, "edit"), row(3, "undo", { undoes: 2 }), row(4, "undo", { undoes: 1 }), row(5, "edit", { restores: 2 })];
  expect(roots(at(0, both))).toEqual({ done: [5], undone: [], lost: [] });
  // Back to the first: the second is still out.
  expect(roots(at(0, [...both.slice(0, 5), row(5, "edit", { restores: 1 })]))).toEqual({ done: [5], undone: [], lost: [[5, 2]] });
  // Lost to an edit before, and back to where it still was.
  const lost = [made, row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "edit"), row(4, "edit", { restores: 1 })];
  expect(roots(at(0, lost))).toEqual({ done: [3, 4], undone: [], lost: [] });
  // Undone again after a redo, it is the same edit.
  const redone = [made, row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "redo", { redoes: 2 }), row(4, "undo", { undoes: 3 }), row(5, "edit"), row(6, "edit", { restores: 3 })];
  expect(roots(at(0, redone))).toEqual({ done: [5, 6], undone: [], lost: [] });
});

it("knows the edits of a group brought back as those first made", () => {
  // 1 and 2 undone, lost to 5, brought back together as 6; that undone and lost to 8.
  const rows = [made, row(1, "edit"), row(2, "edit"), row(3, "undo", { undoes: 2 }), row(4, "undo", { undoes: 1 }), row(5, "edit"), row(6, "edit", { batch_id: batchId.back(5, "x") }), row(7, "undo", { undoes: 6 }), row(8, "edit")];
  expect(roots(at(0, rows))!.lost).toEqual([[8, 6]]);
  // Back to the first: of the two only the second is still out.
  expect(roots(at(0, [...rows, row(9, "edit", { restores: 1 })]))!.lost).toEqual([[8, 2]]);
  expect(roots(at(0, [...rows, row(9, "edit", { restores: 2 })]))!.lost).toEqual([]);
});

it("knows a group brought back, undone and made again past a setting of an empty track", () => {
  // 1 undone, lost to 3, brought back as 4; that undone, made again past 6 as 7; undone, and lost to 9.
  const rows = [
    made, row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "edit"), row(4, "edit", { batch_id: batchId.back(3, "x") }), row(5, "undo", { undoes: 4 }),
    row(6, "edit", { batch_id: batchId.aside("y") }), row(7, "edit", { batch_id: batchId.again(4, "z") }), row(8, "undo", { undoes: 7 }), row(9, "edit"),
  ];
  expect(roots(at(0, rows))!.lost).toEqual([[9, 4]]);
  // Back to where it was in the film: brought back again, its move would be made twice.
  expect(roots(at(0, [...rows, row(10, "edit", { restores: 7 })]))!.lost).toEqual([]);
});

it("doesn't guess what was in the film at a step it doesn't know", () => {
  expect(at(5, [row(6, "edit"), row(7, "undo", { undoes: 6 }), row(8, "edit", { restores: 3 })])).toBeNull();
  expect(roots(at(5, [row(6, "edit"), row(7, "edit", { restores: 3 })]))!.done).toEqual([6, 7]);
});

it("knows which edit the engine's Redo makes again", () => {
  const next = (...rows: Row[]) => nextRedo(new Map([made, ...rows].map((r) => [r.revision, r])), rows.length);
  const [a, undoA, b] = [row(1, "edit"), row(2, "undo", { undoes: 1 }), row(3, "edit")];
  expect(next(a)).toBeUndefined();
  expect(next(a, undoA)).toEqual({ undo: 2, edit: 1 });
  expect(next(a, undoA, b)).toBeUndefined();
  expect(next(a, undoA, b, row(4, "undo", { undoes: 3 }))).toEqual({ undo: 4, edit: 3 });
  // Through redos; and past the one a redo has answered.
  expect(next(a, undoA, row(3, "redo", { redoes: 2 }), row(4, "undo", { undoes: 3 }))).toEqual({ undo: 4, edit: 1 });
  expect(next(a, row(2, "edit"), row(3, "undo", { undoes: 2 }), row(4, "undo", { undoes: 1 }), row(5, "redo", { redoes: 4 }))).toEqual({ undo: 3, edit: 2 });
});
