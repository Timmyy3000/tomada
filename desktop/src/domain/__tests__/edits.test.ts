import { describe, expect, it } from "vitest";
import { demoProject } from "../../adapter/fixtures";
import { applyEdit, clipsAt, sequenceDuration, snapFrame, withLinked } from "../edits";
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
    expect(clipsAt(seq(), 12 * 30).map((c) => c.id)).toEqual(["c-product", "c-interview", "c-interview-a"]);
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
