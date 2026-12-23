import { describe, expect, it } from "vitest";
import { cueAt } from "../captions";
import { applyEdit } from "../edits";
import { groupsOf } from "../layers";
import { levelAt } from "../mix";
import { freeName, lanesOf, nameProblem, partIn, partShift, partsOf } from "../parts";
import type { Clip, Sequence, Track } from "../types";

const clip = (id: string, trackId: string, start: number, duration: number, more: Partial<Clip> = {}): Clip => ({ id, trackId, assetId: "m", start, sourceIn: 0, duration, ...more });
const track = (id: string) => ({ id, ref: id, role: id.startsWith("V") ? "video" : "music" }) as Track;
const fight = { group: "fight" };
/** Two clips with sound and music over both; one clip lies between on another track, and one follows. */
const film = (more: Partial<Sequence> = {}) =>
  ({
    fps: 30,
    frame: { width: 1920, height: 1080 },
    tracks: ["V2", "V1", "A1", "A2"].map(track),
    clips: [clip("intro", "V1", 0, 60), clip("arena", "V1", 90, 60, { ...fight, linkId: "l" }), clip("arena-s", "A1", 90, 60, { ...fight, linkId: "l" }), clip("duel", "V1", 150, 60, fight), clip("music", "A2", 90, 120, fight), clip("react", "V2", 120, 30), clip("end", "V1", 240, 60)],
    layers: [
      { id: "title", kind: "text", words: "FIGHT", start: 100, end: 130, x: 0, y: 0, opacity: 100, group: "fight" },
      { id: "logo", kind: "vector", start: 0, end: 300, x: 0, y: 0, opacity: 100 },
    ],
    captions: { id: "cc", style: {}, cues: [{ id: "c1", start: 95, end: 110, text: "Now", ...fight }, { id: "c2", start: 215, end: 230, text: "Over" }] },
    ...more,
  }) as unknown as Sequence;
const after = (op: Parameters<typeof applyEdit>[1], of = film()) => applyEdit(of, op, () => 1000);
const starts = (seq: Sequence) => Object.fromEntries([...seq.clips, ...(seq.captions?.cues ?? []), ...(seq.layers ?? [])].map((o) => [o.id, o.start]));

describe("a part of the film", () => {
  it("is all that is in its group, over the time of it, and a pair counts as one", () => {
    const [part] = partsOf(film());
    expect(part).toMatchObject({ path: "fight", start: 90, end: 210, count: 5, hidden: false, locked: false });
    expect(part!.clips.map((c) => c.id)).toEqual(["arena", "arena-s", "duel", "music"]);
    expect(partIn(film(), "fight/inner")?.path).toBe("fight");
    expect(partsOf(film({ clips: [], captions: undefined as never }))).toEqual([]);
  });

  it("moves with everything in it, past what lies between, and stops at what is in the way", () => {
    const moved = after({ type: "moveGroup", path: "fight", delta: 5 });
    expect(starts(moved)).toEqual({ intro: 0, arena: 95, "arena-s": 95, duel: 155, music: 95, react: 120, end: 240, c1: 100, c2: 215, title: 105, logo: 0 });
    const [part] = partsOf(film());
    expect(partShift(film(), part!, 100)).toMatchObject({ by: 30, stop: { id: "end" } });
    expect(partShift(film(), part!, -100)).toMatchObject({ by: -30, stop: { id: "intro" } });
    expect(partShift(film({ clips: film().clips.filter((c) => c.id !== "intro") }), part!, -100)).toEqual({ by: -90 });
  });

  it("is made of what is chosen, named and taken apart without anything moving", () => {
    const made = after({ type: "group", path: "outro", clipIds: ["react", "end"] });
    expect(partsOf(made).map((p) => p.path)).toEqual(["fight", "outro"]);
    const named = after({ type: "renameGroup", path: "outro", to: "last" }, made);
    expect(partsOf(named).map((p) => p.path)).toEqual(["fight", "last"]);
    const apart = after({ type: "renameGroup", path: "last", to: null }, named);
    expect(apart.clips).toEqual(film().clips);
    expect(partsOf(after({ type: "group", path: null, clipIds: ["music"] }))[0]!.count).toBe(4);
    expect(after({ type: "removeGroup", path: "fight" }).clips.map((c) => c.id)).toEqual(["intro", "react", "end"]);
  });

  it("is in no picture and silent while it is hidden", () => {
    const hidden = after({ type: "groupState", path: "fight", patch: { hidden: true } });
    expect(partsOf(hidden)[0]!.hidden).toBe(true);
    expect([levelAt(film(), film().clips[4]!, 4), levelAt(hidden, hidden.clips[4]!, 4)]).toEqual([1, 0]);
    expect([cueAt(film(), 100)?.id, cueAt(hidden, 100)?.id, cueAt(hidden, 220)?.id]).toEqual(["c1", undefined, "c2"]);
    expect(hidden.layers!.map((l) => !!l.hidden)).toEqual([true, false]);
    expect(after({ type: "groupState", path: "fight", patch: { hidden: false } }, hidden).layers!.some((l) => l.hidden)).toBe(false);
  });

  it("shows its text by what it says, and a change to that leaves the clips alone", () => {
    const seq = after({ type: "groupState", path: "fight", patch: { locked: false } });
    const bars = groupsOf(seq.layers!, 30);
    expect(bars.map((b) => [b.label, b.group])).toEqual(expect.arrayContaining([["FIGHT", undefined]]));
    const without = after({ type: "removeLayers", ids: ["title"], group: "fight" }, seq);
    expect(without.clips).toHaveLength(7);
    expect(without.layers!.map((l) => l.id)).toEqual(["logo"]);
    // A group with text alone stays the bar it was.
    const only = film({ layers: [{ id: "a", kind: "text", words: "A", start: 0, end: 9, x: 0, y: 0, opacity: 100, group: "card" }] as never });
    expect(groupsOf(after({ type: "master", gainDb: 0 }, only).layers!, 30)[0]!.group).toBe("card");
  });

  it("has a name of its own, and rows enough", () => {
    expect(freeName(film())).toBe("Group 1");
    expect(freeName(after({ type: "group", path: "Group 1", clipIds: ["end"] }))).toBe("Group 2");
    expect([nameProblem(film(), "fight"), nameProblem(film(), "fight", "fight"), nameProblem(film(), "a/b"), nameProblem(film(), "")]).toEqual([expect.stringMatching(/already/), null, expect.stringMatching(/slash/), expect.stringMatching(/needs a name/)]);
    const two = partsOf(after({ type: "group", path: "over", clipIds: ["react"] }));
    expect(lanesOf(two).map((l) => l.map((p) => p.path))).toEqual([["fight"], ["over"]]);
  });
});
