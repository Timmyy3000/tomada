import { expect, it } from "vitest";
import { batchId, stepsOf, type Row } from "../steps";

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
