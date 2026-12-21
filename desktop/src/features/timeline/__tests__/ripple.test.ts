import { describe, expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { applyEdit } from "../../../domain/edits";
import type { EditOp } from "../../../domain/edits";
import type { Sequence } from "../../../domain/types";
import { ripplePlan } from "../editMath";

const FPS = 30;
const s = (sec: number) => sec * FPS;
/**
 * The demo: V1 street 0–6, interview 6–24 (source 10), beach 24–32; A1 the interview's sound 6–24, linked;
 * V2 title 0–4, product 12–20, still 26–30; A2 music 0–30.
 */
const demo = () => demoProject();
/** No two clips share time on a track. */
const overlaps = (seq: Sequence) =>
  seq.clips.some((a) => seq.clips.some((b) => a !== b && a.trackId === b.trackId && a.start < b.start + b.duration && b.start < a.start + a.duration));
/** Apply a plan op by op, as the engine checks it: every op must leave no overlap, or the whole batch is refused. */
const apply = (seq: Sequence, plan: ReturnType<typeof ripplePlan>) => {
  if (!plan.ok) throw new Error(plan.reason);
  const ops: EditOp[] = plan.op.type === "batch" ? plan.op.ops : [plan.op];
  return ops.reduce((acc, op, i) => {
    const next = applyEdit(acc, op, () => s(600));
    if (overlaps(next)) throw new Error(`op ${i} (${op.type}) overlaps: the engine would refuse the batch`);
    return next;
  }, seq);
};
const at = (seq: Sequence, id: string) => {
  const c = seq.clips.find((x) => x.id === id)!;
  return { start: c.start / FPS, duration: c.duration / FPS, sourceIn: c.sourceIn / FPS };
};
const lock = (seq: Sequence, id: string): Sequence => ({ ...seq, tracks: seq.tracks.map((t) => (t.id === id ? { ...t, locked: true } : t)) });

describe("ripple (13E)", () => {
  it("Q trims the selected clip's start to the playhead with its sound, closes the gap and joins at the old start", () => {
    const { sequence: seq, media } = demo();
    const plan = ripplePlan(seq, "start", s(10), ["c-interview", "c-interview-a"], media);
    expect(plan).toMatchObject({ ok: true, join: s(6) });
    const after = apply(seq, plan);
    expect(at(after, "c-interview")).toEqual({ start: 6, duration: 14, sourceIn: 14 });
    expect(at(after, "c-interview-a")).toEqual({ start: 6, duration: 14, sourceIn: 14 });
    expect(at(after, "c-beach").start).toBe(20);
    // Tracks with nothing trimmed keep their place.
    expect(at(after, "c-still").start).toBe(26);
    expect(at(after, "c-music")).toEqual(at(seq, "c-music"));
  });

  it("W trims the end to the playhead and pulls what follows up to it; the playhead stays at the join", () => {
    const { sequence: seq, media } = demo();
    const plan = ripplePlan(seq, "end", s(10), ["c-interview"], media);
    expect(plan).toMatchObject({ ok: true, join: s(10) });
    const after = apply(seq, plan);
    expect(at(after, "c-interview")).toEqual({ start: 6, duration: 4, sourceIn: 10 });
    expect(at(after, "c-interview-a")).toEqual({ start: 6, duration: 4, sourceIn: 10 });
    expect(at(after, "c-beach").start).toBe(10);
  });

  it("with nothing selected, trims every clip under the playhead on unlocked tracks", () => {
    const { sequence: seq, media } = demo();
    const plan = ripplePlan(lock(seq, "t-v2"), "start", s(14), [], media);
    expect(plan.ok && plan.ids.sort()).toEqual(["c-interview", "c-interview-a", "c-music"]);
  });

  it("ripple delete removes the clip and its sound and closes the gap", () => {
    const { sequence: seq, media } = demo();
    const plan = ripplePlan(seq, "delete", s(0), ["c-interview"], media);
    expect(plan).toMatchObject({ ok: true, join: s(6) });
    const after = apply(seq, plan);
    expect(after.clips.some((c) => c.assetId === "m-interview")).toBe(false);
    expect(at(after, "c-beach").start).toBe(6);
    expect(at(after, "c-street").start).toBe(0);
  });

  it("moves clips front first, so two shifting on one track never land on each other", () => {
    const { sequence: seq, media } = demo();
    // Ripple deleting street alone: interview (6 -> 0) and beach (24 -> 18) both shift on V1.
    const after = apply(seq, ripplePlan(seq, "delete", 0, ["c-street"], media));
    expect([at(after, "c-interview").start, at(after, "c-beach").start]).toEqual([0, 18]);
  });

  it("is one batch: one undo step", () => {
    const { sequence: seq, media } = demo();
    const plan = ripplePlan(seq, "delete", s(0), ["c-street", "c-beach"], media);
    expect(plan.ok && plan.op.type).toBe("batch");
    const after = apply(seq, plan);
    // Interview moves up by street's length, and its sound with it.
    expect(at(after, "c-interview").start).toBe(0);
    expect(at(after, "c-interview-a").start).toBe(0);
  });

  it("refuses the whole ripple when it would touch a locked track, naming it", () => {
    const { sequence: seq, media } = demo();
    expect(ripplePlan(lock(seq, "t-a1"), "start", s(10), ["c-interview"], media)).toEqual({ ok: false, reason: "A1 is locked, so nothing was rippled." });
    expect(ripplePlan(lock(seq, "t-v1"), "delete", 0, ["c-interview-a"], media)).toEqual({ ok: false, reason: "V1 is locked, so nothing was rippled." });
  });

  it("closes the same gap on a linked partner's track, so links stay in sync", () => {
    const { sequence, media } = demo();
    // Beach gets linked sound on A2 (in place of the music).
    const seq: Sequence = {
      ...sequence,
      clips: [...sequence.clips.filter((c) => c.id !== "c-music").map((c) => (c.id === "c-beach" ? { ...c, linkId: "l-beach" } : c)), { ...sequence.clips.find((c) => c.id === "c-beach")!, id: "c-beach-a", trackId: "t-a2", linkId: "l-beach" }],
    };
    const after = apply(seq, ripplePlan(seq, "start", s(3), ["c-street"], media));
    expect(at(after, "c-street")).toEqual({ start: 0, duration: 3, sourceIn: 3 });
    for (const id of ["c-interview", "c-interview-a"]) expect(at(after, id).start).toBe(3);
    for (const id of ["c-beach", "c-beach-a"]) expect(at(after, id).start).toBe(21);
    // A locked partner track refuses it, by name.
    expect(ripplePlan(lock(seq, "t-a2"), "start", s(3), ["c-street"], media)).toEqual({ ok: false, reason: "A2 is locked, so nothing was rippled." });
    // So does a clip sitting in the gap on a partner's track.
    const blocked: Sequence = { ...seq, clips: [...seq.clips, { ...sequence.clips.find((c) => c.id === "c-music")!, id: "c-fx", start: s(1), duration: s(1) }] };
    expect(ripplePlan(blocked, "start", s(3), ["c-street"], media)).toEqual({ ok: false, reason: "That would cut into warm-loop.m4a on A2, so nothing was rippled." });
  });

  it("says why when there's nothing to ripple", () => {
    const { sequence: seq, media } = demo();
    expect(ripplePlan(seq, "start", s(3), ["c-beach"], media)).toEqual({ ok: false, reason: "Nothing selected is under the playhead." });
    expect(ripplePlan(seq, "end", s(40), [], media)).toEqual({ ok: false, reason: "Nothing is under the playhead." });
    expect(ripplePlan(seq, "delete", 0, [], media)).toEqual({ ok: false, reason: "Select the clips to ripple delete." });
  });
});
