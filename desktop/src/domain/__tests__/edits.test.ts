import { describe, expect, it } from "vitest";
import { demoProject } from "../../adapter/fixtures";
import { applyEdit, clipsAt, removeTrackBlocked, sequenceDuration, snapFrame, withLinked } from "../edits";
import { formatCompact, formatDuration, formatTimecode, parseClock } from "../time";

const seq = () => demoProject().sequence;
const dur = () => 72 * 30;

describe("edits", () => {
  it("demo cut is 32 s", () => expect(sequenceDuration(seq())).toBe(32 * 30));

  it("moves linked clips together and never before 0", () => {
    const s = seq();
    const ids = withLinked(s, ["c-interview"]);
    expect(ids.sort()).toEqual(["c-interview", "c-interview-a"]);
    const moved = applyEdit(s, { type: "move", clipIds: ids, delta: -10_000 }, dur);
    expect(moved.clips.find((c) => c.id === "c-interview")!.start).toBe(0);
    expect(moved.clips.find((c) => c.id === "c-interview-a")!.start).toBe(0);
  });

  it("trims start within source bounds and keeps 1 frame minimum", () => {
    const s = seq();
    const t = applyEdit(s, { type: "trim", clipId: "c-interview", edge: "start", delta: -1000 }, dur);
    const c = t.clips.find((x) => x.id === "c-interview")!;
    // Timeline 0 is the tighter bound here (start 6 s, source in 10 s).
    expect(c.start).toBe(0);
    expect(c.sourceIn).toBe(300 - 180);
    const t2 = applyEdit(s, { type: "trim", clipId: "c-street", edge: "end", delta: -10_000 }, dur);
    expect(t2.clips.find((x) => x.id === "c-street")!.duration).toBe(1);
  });

  it("splits at a frame and preserves source continuity", () => {
    const t = applyEdit(seq(), { type: "split", clipIds: ["c-beach"], at: 28 * 30 }, dur);
    const parts = t.clips.filter((c) => c.assetId === "m-beach").sort((a, b) => a.start - b.start);
    expect(parts).toHaveLength(2);
    expect(parts[1]!.sourceIn).toBe(parts[0]!.sourceIn + parts[0]!.duration);
  });

  it("moves a track among its kind with its clips, renumbering refs by place (22H)", () => {
    const s = seq();
    const t = applyEdit(s, { type: "moveTrack", trackId: "t-a2", to: "t-a1" }, dur);
    expect(t.tracks.map((x) => `${x.id} ${x.ref}`)).toEqual(["t-v2 V2", "t-v1 V1", "t-a2 A1", "t-a1 A2"]);
    expect(t.clips).toEqual(s.clips);
    const v = applyEdit(s, { type: "moveTrack", trackId: "t-v1", to: "t-v2" }, dur);
    expect(v.tracks.map((x) => `${x.id} ${x.ref}`).slice(0, 2)).toEqual(["t-v1 V2", "t-v2 V1"]);
    // Never across kinds.
    expect(applyEdit(s, { type: "moveTrack", trackId: "t-a1", to: "t-v1" }, dur)).toBe(s);
  });

  it("skips locked tracks", () => {
    let s = applyEdit(seq(), { type: "track", trackId: "t-v1", patch: { locked: true } }, dur);
    s = applyEdit(s, { type: "delete", clipIds: ["c-street"] }, dur);
    expect(s.clips.some((c) => c.id === "c-street")).toBe(true);
  });

  it("snaps to nearby edges", () => {
    expect(snapFrame(seq(), 182, 5, [])).toBe(180);
    expect(snapFrame(seq(), 200, 5, [])).toBe(200);
  });

  it("orders clips under the playhead top track first", () => {
    expect(clipsAt(seq(), 12 * 30).map((c) => c.id)).toEqual(["c-product", "c-interview", "c-interview-a", "c-music"]);
  });
});

describe("time", () => {
  it("formats", () => {
    expect(formatCompact(12 * 30, 30)).toBe("0:12");
    expect(formatTimecode(12 * 30 + 1, 30)).toBe("00:00:12:01");
    expect(formatDuration(72 * 30, 30)).toBe("1 min 12 s");
    expect(parseClock("0:11", 30)).toBe(330);
    expect(parseClock("x", 30)).toBeNull();
  });
});

describe("review fixes: split ids and overlap precedence", () => {
  it("splitting the same frame twice never reuses an id or link id", () => {
    let s = seq();
    const at = 12 * 30;
    s = applyEdit(s, { type: "split", clipIds: ["c-interview", "c-interview-a"], at }, dur);
    const right = s.clips.filter((c) => c.start === at && c.assetId === "m-interview");
    expect(right).toHaveLength(2);
    expect(right[0]!.linkId).toBe(right[1]!.linkId);
    // Move the right pieces away, extend the left ones back over the frame, split again.
    s = applyEdit(s, { type: "move", clipIds: right.map((c) => c.id), delta: 30 * 30 }, dur);
    s = applyEdit(s, { type: "trim", clipId: "c-interview", edge: "end", delta: 120 }, dur);
    s = applyEdit(s, { type: "trim", clipId: "c-interview-a", edge: "end", delta: 120 }, dur);
    s = applyEdit(s, { type: "split", clipIds: ["c-interview", "c-interview-a"], at }, dur);
    const ids = s.clips.map((c) => c.id);
    expect(new Set(ids).size).toBe(ids.length);
    const second = s.clips.filter((c) => c.start === at && c.assetId === "m-interview");
    expect(second).toHaveLength(2);
    expect(second[0]!.linkId).toBe(second[1]!.linkId);
    expect(second[0]!.linkId).not.toBe(right[0]!.linkId);
  });

  it("on one track the clip added last is on top", () => {
    const s = applyEdit(seq(), { type: "insert", id: "late", clip: { trackId: "t-v1", assetId: "m-harbor", start: 300, sourceIn: 0, duration: 90 } }, dur);
    expect(clipsAt(s, 330).filter((c) => c.trackId === "t-v1")[0]!.id).toBe("late");
  });
});

describe("removeTrack", () => {
  it("deletes the row and its clips in one op; partners on other rows keep their clips and lose the link", () => {
    const s = seq();
    const out = applyEdit(s, { type: "removeTrack", trackId: "t-v1" }, dur);
    expect(out.tracks.map((t) => t.id)).toEqual(["t-v2", "t-a1", "t-a2"]);
    expect(out.clips.some((c) => c.trackId === "t-v1")).toBe(false);
    // The interview sound on A1 stays where it was, unlinked.
    const sound = out.clips.find((c) => c.id === "c-interview-a")!;
    expect(sound).not.toHaveProperty("linkId");
    expect(sound.start).toBe(s.clips.find((c) => c.id === "c-interview-a")!.start);
    // Everything else is untouched.
    expect(out.clips.filter((c) => c.trackId !== "t-a1")).toEqual(s.clips.filter((c) => c.trackId !== "t-v1" && c.trackId !== "t-a1"));
  });

  it("leaves a locked row, the last picture row and the last sound row alone, with a reason", () => {
    const s = seq();
    const locked = applyEdit(s, { type: "track", trackId: "t-v2", patch: { locked: true } }, dur);
    expect(removeTrackBlocked(locked, "t-v2")).toBe("V2 is locked. Unlock it to delete it.");
    expect(applyEdit(locked, { type: "removeTrack", trackId: "t-v2" }, dur)).toBe(locked);

    const onePicture = applyEdit(s, { type: "removeTrack", trackId: "t-v2" }, dur);
    expect(removeTrackBlocked(onePicture, "t-v1")).toBe("A timeline keeps at least one picture track.");
    const oneSound = applyEdit(s, { type: "removeTrack", trackId: "t-a2" }, dur);
    expect(removeTrackBlocked(oneSound, "t-a1")).toBe("A timeline keeps at least one sound track.");
    expect(removeTrackBlocked(s, "t-v2")).toBeNull();
  });
});
