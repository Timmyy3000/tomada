import { describe, expect, it } from "vitest";
import { applyEdit, clipEnd, sequenceDuration } from "../edits";
import { setLength, shiftOps } from "../../features/timeline/speedEdits";
import { backwards, behindHold, holds, lasting, laterThan, lengths, nextPercent, percent, room, sourceAt, sourceSpan, speedProblem, speedWords, type SpeedOp } from "../speed";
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
    expect(behindHold(held, hold).clips.map((c) => [c.trackId, c.start]).sort()).toEqual([["A1", 120], ["A1", 80], ["V1", 80]]);
  });

  it("takes a whole group along with a clip of it, and of its own group what begins later", () => {
    const layer = (id: string, start: number, group?: string) => ({ id, kind: "text", words: id, start, end: start + 20, x: 0, y: 0, opacity: 100, ...(group ? { group } : {}) });
    const cue = (id: string, start: number, group?: string) => ({ id, start, end: start + 15, text: id, ...(group ? { group } : {}) });
    const film = { ...seq([
      clip("v", "V1", 0, 60, { group: "talk" }), clip("b", "V1", 60, 30, { group: "talk" }), clip("under", "A2", 0, 200, { group: "talk" }), clip("late", "A3", 70, 20, { group: "talk/end" }),
      clip("w", "V1", 90, 30, { group: "fight" }), clip("music", "A1", 80, 60, { group: "fight" }), clip("free", "A1", 200, 30),
    ], ["V1", "A1", "A2", "A3"].map((t) => track(t))), layers: [layer("title", 85, "fight"), layer("own", 65, "talk"), layer("early", 10, "talk"), layer("logo", 100)], captions: { id: "cc", style: {}, cues: [cue("c0", 5, "talk"), cue("c1", 62, "talk"), cue("c2", 95, "fight"), cue("c3", 130)] } } as unknown as Sequence;
    const all = (s: Sequence) => Object.fromEntries([...s.clips, ...s.captions!.cues, ...s.layers!].map((o) => [o.id, o.start]));
    const now = all(applyEdit(film, to(90), () => 400));
    expect(now).toEqual({ v: 0, b: 90, under: 0, late: 100, w: 120, music: 110, free: 200, title: 115, own: 95, early: 10, logo: 100, c0: 5, c1: 92, c2: 125, c3: 160 });
    expect(all(applyEdit(film, to(90, { push: false, clipId: "music" }), () => 400))).toEqual(all(film));
    // In no group: the groups behind it go, and with their captions every later one.
    const alone = { ...film, clips: film.clips.map((c) => (c.id === "v" ? clip("v", "V1", 0, 60) : c)) };
    expect(all(applyEdit(alone, to(90), () => 400))).toMatchObject({ b: 90, under: 30, late: 100, w: 120, music: 110, title: 115, early: 40, c0: 35, c3: 160, logo: 100, free: 200 });
    // One of them locked: said before it is asked.
    expect(speedProblem({ ...film, layerGroups: [{ path: "fight", locked: true }] }, to(90))).toBe("The group “fight” is locked, so it can’t move along. Unlock it, or let the later clips stay.");
    // A held frame that lasts longer moves the same, as edits: whatever has to pass by what.
    const held = applyEdit(film, { type: "hold", clipId: "v", at: 30, duration: 30 }, () => 400);
    expect(all(held)).toMatchObject({ b: 90, w: 120, title: 115, c1: 92, c3: 160, under: 0 });
    const hold = held.clips.find(holds)!;
    const longer = applyEdit(held, { type: "batch", ops: [...shiftOps(behindHold(held, hold), 15, sequenceDuration(held)), { type: "trim", clipId: hold.id, edge: "end", delta: 15 }] }, () => 400);
    const by = Object.entries(all(longer)).filter(([id, start]) => start !== all(held)[id]).map(([id, start]) => [id, start - all(held)[id]!]);
    expect(new Set(by.map(([, d]) => d))).toEqual(new Set([15]));
    expect(by.map(([id]) => id)).toEqual(expect.arrayContaining(["b", "w", "music", "late", "title", "own", "c1", "c2", "c3"]));
    expect(by.map(([id]) => id)).not.toEqual(expect.arrayContaining(["under"]));
  });

  it("takes later captions along with those of any group that goes, and the groups they are in", async () => {
    const cue = (id: string, start: number, group?: string) => ({ id, start, end: start + 10, text: `Words of ${id}`, ...(group ? { group } : {}) });
    const film = (...cues: object[]) =>
      ({ ...seq([clip("v", "V1", 0, 60), clip("w", "V1", 60, 30, { group: "fight" }), clip("far", "A2", 200, 30, { group: "outro/deep" }), clip("last", "A1", 300, 30, { group: "end" })]), captions: { id: "cc", style: {}, cues } }) as unknown as Sequence;
    const all = (s: Sequence) => Object.fromEntries([...s.clips, ...s.captions!.cues].map((o) => [o.id, o.start]));
    // "outro" goes for its caption, which begins before its clip; "end" has none that is later and stays.
    const cues = [cue("early", 50), cue("mine", 65, "fight"), cue("loose", 80), cue("theirs", 180, "outro"), cue("behind", 240)];
    const was = all(film(...cues));
    expect(all(applyEdit(film(...cues), to(90), () => 400))).toEqual({ ...was, w: 90, mine: 95, loose: 110, far: 230, theirs: 210, behind: 270 });
    // One of a further group whose first caption is the earlier: what lies behind that one goes too.
    const chain = film(cue("first", 62, "outro"), cue("between", 75), cue("mine", 90, "fight"), cue("theirs", 180, "outro"));
    expect(all(applyEdit(chain, to(90), () => 400))).toMatchObject({ first: 92, between: 105, mine: 120, theirs: 210, far: 230, last: 300 });
    // Without captions in the group those of nobody stay.
    expect(all(applyEdit(film(cue("loose", 80)), to(90), () => 400))).toMatchObject({ w: 90, loose: 80 });
    // A held frame that is made longer sends the same, one edit after the other, also with a caption after the last clip.
    const held = applyEdit(film(...cues, cue("after", 500)), { type: "hold", clipId: "v", at: 30, duration: 30 }, () => 400);
    for (const by of [40, -10]) {
      const later = behindHold(held, held.clips.find(holds)!);
      const now = all(applyEdit(held, { type: "batch", ops: shiftOps(later, by, sequenceDuration(held)) }, () => 400));
      const goes = [...later.clips, ...later.cues].map((o) => o.id);
      expect(goes).toEqual(expect.arrayContaining(["w", "far", "mine", "loose", "theirs", "behind", "after"]));
      expect(now).toEqual(Object.fromEntries(Object.entries(all(held)).map(([id, start]) => [id, goes.includes(id) ? start + by : start])));
    }
    // Closing up, one that stays is in the way.
    expect(speedProblem(film(...cues), to(56))).toBeNull();
    expect(speedProblem(film(...cues), to(30))).toBe("The caption “Words of early” stays, and a later one would land on it. Move or shorten it first, or let the later clips stay.");
    // The same of a held frame made shorter: nothing is sent.
    const over = { ...held, captions: { ...held.captions!, cues: [...held.captions!.cues, { id: "x", start: 80, end: 90, text: "In the way" }] } } as Sequence;
    const api = { getState: () => ({ project: { sequence: over }, tryEdit: () => Promise.reject(new Error("sent")) }) } as unknown as Parameters<typeof setLength>[0];
    expect(await setLength(api, held.clips.find(holds)!, "it", 20, true)).toMatch(/^The caption “In the way” stays/);
  });

  it("moves each later caption once and by as much, whatever takes it along", () => {
    let seed = 7;
    const r = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    let joined = 0;
    for (let k = 0; k < 400; k++) {
      // One clip to change, others behind it and on a further track, in groups that lie in each other's captions.
      const of = () => ({ ...(r(3) ? { group: ["a", "a/x", "b", "c"][r(4)]! } : {}) });
      const clips = [clip("v", "V1", 0, 60), ...[60, 100, 140].map((at, i) => clip(`w${i}`, "V1", at, 30, of())), ...[70, 160, 230].map((at, i) => clip(`f${i}`, "A2", at, 40, of()))];
      const cues = Array.from({ length: 8 }, (_, i) => ({ id: `q${i}`, start: 62 + i * 25 + r(8), end: 80 + i * 25, text: `${i}`, ...of() }));
      const film = { ...seq(clips), captions: { id: "cc", style: {}, cues } } as unknown as Sequence;
      const later = laterThan(film, [film.clips[0]!]);
      expect(new Set(later.cues).size).toBe(later.cues.length);
      if (later.groups.length > 1) joined++;
      const goes = new Set(later.cues.map((c) => c.id));
      const once = cues.map((c) => c.start + (goes.has(c.id) ? 30 : 0));
      expect(applyEdit(film, to(90), () => 400).captions!.cues.map((c) => c.start)).toEqual(once);
      // As single edits, which a held frame sends: a caption in a group goes with it and not by itself too.
      const sent = applyEdit(film, { type: "batch", ops: shiftOps(later, 30, sequenceDuration(film)) }, () => 400);
      expect(Object.fromEntries(sent.captions!.cues.map((c) => [c.id, c.start]))).toEqual(Object.fromEntries(cues.map((c, i) => [c.id, once[i]])));
    }
    expect(joined).toBeGreaterThan(50);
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
