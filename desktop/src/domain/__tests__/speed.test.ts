import { describe, expect, it } from "vitest";
import { applyEdit, clipEnd } from "../edits";
import { backwards, behindHold, holds, lasting, lengths, nextPercent, percent, room, sourceAt, sourceSpan, speedProblem, speedWords, type SpeedOp } from "../speed";
import type { Clip, Sequence, Track } from "../types";

const clip = (id: string, trackId: string, start: number, duration: number, more: Partial<Clip> = {}): Clip => ({ id, trackId, assetId: "m", start, sourceIn: 10, duration, ...more });
const track = (id: string, more: Partial<Track> = {}) => ({ id, ref: id, role: id.startsWith("V") ? "video" : "audio", ...more }) as Track;
/** A pair, a pair right behind it, and music on a track of its own. */
const seq = (clips: Clip[] = [clip("v", "V1", 30, 60, { linkId: "l" }), clip("s", "A1", 30, 60, { linkId: "l" }), clip("w", "V1", 90, 30, { linkId: "k" }), clip("t", "A1", 90, 30, { linkId: "k" }), clip("m", "A2", 0, 300)], tracks = ["V1", "A1", "A2"].map((t) => track(t))): Sequence => ({ fps: 30, frame: { width: 1920, height: 1080 }, tracks, clips }) as unknown as Sequence;
const after = (op: Parameters<typeof applyEdit>[1], of = seq()) => {
  const out = applyEdit(of, op, () => 400);
  return (id: string) => out.clips.find((c) => c.id === id)!;
};
const to = (duration: number, more: Partial<SpeedOp> = {}): SpeedOp => ({ type: "speed", clipId: "v", duration, backwards: false, push: true, ...more });

describe("the speed of a clip", () => {
  it("plays the same stretch in another time, with its sound, and moves later clips along", () => {
    const at = after(to(30));
    expect([at("v"), at("s")].map((c) => [c.start, c.duration, c.sourceIn, c.speed])).toEqual([[30, 30, 10, 2], [30, 30, 10, 2]]);
    expect([at("w"), at("t"), at("m")].map((c) => c.start)).toEqual([60, 60, 0]);
    expect(sourceSpan(at("v"))).toEqual([10, 70]);
    // And back: as filmed is no speed at all.
    const back = applyEdit(applyEdit(seq(), to(30), () => 400), to(60), () => 400);
    expect(back.clips).toEqual(seq().clips);
  });

  it("goes back from the end of what it plays, and forwards again as it was", () => {
    const at = after(to(60, { backwards: true }));
    expect([at("v").sourceIn, at("v").speed, sourceAt(at("v"), 60)]).toEqual([70, -1, 10]);
    expect(sourceSpan(at("v"))).toEqual([10, 70]);
    const twice = applyEdit(applyEdit(seq(), to(60, { backwards: true }), () => 400), to(60), () => 400);
    expect(twice.clips).toEqual(seq().clips);
  });

  it("holds a frame: what is behind it waits, picture and sound", () => {
    const out = applyEdit(seq(), { type: "hold", clipId: "v", at: 50, duration: 30 }, () => 400);
    const row = (t: string) => out.clips.filter((c) => c.trackId === t).sort((a, b) => a.start - b.start).map((c) => [c.start, c.duration, c.sourceIn, c.speed]);
    expect(row("V1")).toEqual([[30, 20, 10, undefined], [50, 30, 30, 0], [80, 40, 30, undefined], [120, 30, 10, undefined]]);
    expect(row("A1")).toEqual([[30, 20, 10, undefined], [80, 40, 30, undefined], [120, 30, 10, undefined]]);
    expect(out.clips.find(holds)!.linkId).toBeUndefined();
    const again = out.clips.filter((c) => c.start === 80);
    expect(again[0]!.linkId).toBe(again[1]!.linkId);
  });

  it("trims and splits by its own clock", () => {
    const quick = applyEdit(seq(), to(30), () => 400);
    expect(after({ type: "trim", clipId: "v", edge: "start", delta: 5 }, quick)("v")).toMatchObject({ start: 35, sourceIn: 20, duration: 25 });
    // 330 frames of the file are left behind it: 165 at double speed, and 5 before it.
    expect(room(quick.clips[0]!, 400)).toEqual({ start: 5, end: 165 });
    const cut = applyEdit(quick, { type: "split", clipIds: ["v"], at: 40 }, () => 400);
    expect(cut.clips.filter((c) => c.trackId === "V1" && c.start < 60).map((c) => [c.start, c.sourceIn])).toEqual([[30, 10], [40, 30]]);
    // Backwards its start is where the file goes on.
    const back = applyEdit(seq(), to(60, { backwards: true }), () => 400);
    expect(room(back.clips[0]!, 400)).toEqual({ start: 330, end: 10 });
    expect(after({ type: "trim", clipId: "v", edge: "end", delta: 25 }, back)("v").duration).toBe(70);
    expect(room({ ...back.clips[0]!, speed: 0 }, 400)).toEqual({ start: Infinity, end: Infinity });
  });

  it("reads as it was typed, though clips last whole frames", () => {
    const short = clip("x", "V1", 0, 10);
    for (const p of [80, 33, 150, 200, 1000]) {
      const at = after({ ...to(lasting(short, p)), clipId: "x" }, seq([short]))("x");
      expect([p, percent(at)]).toEqual([p, p]);
    }
    expect([undefined, 0, -1, 2, -0.5].map((speed) => speedWords({ ...short, duration: 60, ...(speed === undefined ? {} : { speed }) }))).toEqual([null, "Held frame", "Backwards", "200%", "50%, backwards"]);
    expect(backwards({ ...short, speed: -2 })).toBe(true);
  });

  it("keeps a later sound that begins before its picture so, and closes up as far as the longest needs", () => {
    // The sound of the next clip begins under this one's picture (a J cut), on another track.
    const early = seq([clip("v", "V1", 0, 60), clip("w", "V1", 60, 30, { linkId: "k" }), clip("t", "A1", 50, 40, { linkId: "k" })]);
    const at = after(to(90), early);
    expect([at("w").start, at("t").start]).toEqual([90, 80]);
    // Its own sound goes on for longer than its picture: what is behind either moves by one time.
    const long = seq([clip("v", "V1", 0, 60, { linkId: "l" }), clip("s", "A1", 0, 80, { linkId: "l" }), clip("w", "V1", 90, 30), clip("t", "A1", 90, 30)]);
    const then = after(to(30), long);
    expect([then("s").duration, then("w").start, then("t").start]).toEqual([40, 60, 60]);
  });

  it("doesn't call a clip backwards that only goes a little faster than it reads", () => {
    const near = clip("x", "V1", 0, 10, { speed: 1.02 });
    expect([percent(near), speedWords(near), speedWords({ ...near, speed: -1.02 })]).toEqual([100, null, "Backwards"]);
  });

  it("stays within what the engine takes, and steps to the next percent that makes a difference", () => {
    const c = clip("x", "V1", 0, 1001);
    expect(lengths(c)).toEqual({ least: 11, most: 100100 });
    expect([lasting(c, 10000), lasting(c, 1)]).toEqual([11, 100100]);
    expect([nextPercent(c, 100, 1, 25, 400), nextPercent(c, 100, -1, 25, 400)]).toEqual([101, 99]);
    const short = clip("x", "V1", 0, 10);
    expect([nextPercent(short, 100, 1, 25, 400), lasting(short, nextPercent(short, 100, 1, 25, 400))]).toEqual([106, 9]);
    expect(nextPercent(c, 400, 1, 25, 400)).toBe(400);
  });

  it("knows what waits behind a held frame: its sound's track too", () => {
    const held = applyEdit(seq([...seq().clips.slice(0, 2), clip("next", "A1", 90, 30)]), { type: "hold", clipId: "v", at: 50, duration: 30 }, () => 400);
    const hold = held.clips.find(holds)!;
    // The second half with its sound, and a sound by itself behind that.
    expect(behindHold(held, hold).map((c) => [c.trackId, c.start]).sort()).toEqual([["A1", 120], ["A1", 80], ["V1", 80]]);
  });

  it("says what is in the way", () => {
    expect(speedProblem(seq(), to(90))).toBeNull();
    expect(speedProblem(seq(), to(90, { push: false }))).toBe("That is 1.00 s longer than there is room for. Let the later clips move along.");
    expect(speedProblem(seq(), to(30, { push: false }))).toBeNull();
    expect(after(to(30, { push: false }))("w").start).toBe(90);
    const locked = seq(undefined, [track("V1"), track("A1", { locked: true }), track("A2")]);
    expect(speedProblem(locked, to(90))).toMatch(/^A1 is locked/);
    expect(clipEnd(after(to(90))("v"))).toBe(120);
  });
});
