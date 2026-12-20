import { describe, expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { applyEdit } from "../../../domain/edits";
import {
  chooseTrack,
  describeShift,
  insertOps,
  moveDelta,
  moveLabel,
  placementConsequence,
  splitTargets,
  trimDelta,
  trimReadout,
  waveform,
  type DragContext,
} from "../editMath";
import { rulerSteps, scrollForZoom, timelineScale, timeToX, xToTime } from "../timelineMath";

const FPS = 30;
const project = () => demoProject();
const ctx = (over: Partial<DragContext> = {}): DragContext => {
  const p = project();
  return { seq: p.sequence, media: p.media, playhead: 12 * FPS, snapping: true, threshold: 8, ...over };
};

describe("ruler math", () => {
  it("puts 0:12 at 37.5% of the usable ruler in Fit and ends the cut inside the right edge", () => {
    const sc = timelineScale(1096, 32 * FPS, 1, FPS);
    expect(sc.usable).toBe(964);
    expect(timeToX(12 * FPS, sc.pxPerFrame) / sc.usable).toBeCloseTo(0.375, 6);
    expect(timeToX(32 * FPS, sc.pxPerFrame)).toBeCloseTo(964, 6);
  });

  it("round-trips x and time and clamps", () => {
    const sc = timelineScale(1096, 32 * FPS, 4, FPS);
    expect(xToTime(timeToX(361, sc.pxPerFrame), sc.pxPerFrame, 960)).toBe(361);
    expect(xToTime(-50, sc.pxPerFrame, 960)).toBe(0);
    expect(xToTime(1e9, sc.pxPerFrame, 960)).toBe(960);
  });

  it("labels every 4 s with 1 s minor ticks at Fit on a 32 s cut", () => {
    const sc = timelineScale(1096, 32 * FPS, 1, FPS);
    expect(rulerSteps(sc.pxPerFrame * FPS)).toEqual({ major: 4, minor: 1 });
    expect(rulerSteps(sc.pxPerFrame * FPS * 8).major).toBeLessThan(4);
  });

  it("keeps the playhead at the same screen offset when zooming", () => {
    const before = timelineScale(1096, 960, 1, FPS);
    const after = timelineScale(1096, 960, 2, FPS);
    const scroll = scrollForZoom({ frame: 360, prevPxPerFrame: before.pxPerFrame, nextPxPerFrame: after.pxPerFrame, prevScroll: 0, viewport: 964, contentWidth: after.contentWidth });
    expect(360 * after.pxPerFrame - scroll).toBeCloseTo(360 * before.pxPerFrame, 6);
  });
});

describe("drag math", () => {
  it("snaps a moved clip's start to the playhead within the threshold", () => {
    // product.mp4 starts at 12 s; drag it 1 s later with the playhead at 13 s minus 5 frames.
    const r = moveDelta(ctx({ playhead: 13 * FPS - 5 }), ["c-product"], FPS);
    expect(r.delta).toBe(FPS - 5);
    expect(r.snap?.label).toBe("Snaps to playhead");
  });

  it("snaps to other clip edges and ignores targets when snapping is off", () => {
    // street ends at 6 s. Move product (12 s) by -5.9 s → start 6.1 s, 3 frames off the edge.
    const raw = -(6 * FPS - 3);
    expect(moveDelta(ctx({ playhead: 0 }), ["c-product"], raw)).toMatchObject({ delta: -6 * FPS, snap: { label: "Snaps to end of street.mov" } });
    expect(moveDelta(ctx({ snapping: false }), ["c-product"], raw)).toEqual({ delta: raw, snap: null });
  });

  it("never moves before 0 and skips locked tracks", () => {
    expect(moveDelta(ctx({ snapping: false }), ["c-product"], -99999).delta).toBe(-12 * FPS);
    const p = project();
    p.sequence.tracks = p.sequence.tracks.map((t) => (t.id === "t-v2" ? { ...t, locked: true } : t));
    expect(moveDelta(ctx({ seq: p.sequence }), ["c-product"], 30).delta).toBe(0);
  });

  it("clamps trims to the source and describes them", () => {
    const p = project();
    const product = p.sequence.clips.find((c) => c.id === "c-product")!;
    const r = trimDelta(ctx({ snapping: false }), product, "end", 99, 8 * FPS);
    expect(r.delta).toBe(0); // already uses the whole 8 s file
    const shorter = trimDelta(ctx({ snapping: false }), product, "end", -2 * FPS, 8 * FPS);
    expect(trimReadout(product, "end", shorter.delta, 8 * FPS, FPS)).toBe("End 0:18 · 6 s of 8 s used · 2 s trimmed");
  });

  it("writes human labels", () => {
    expect(moveLabel(["product.mp4"], -6, FPS)).toBe("Moved product.mp4 6 frames earlier");
    expect(describeShift(45, FPS)).toBe("1.5 s later");
    expect(describeShift(1, FPS)).toBe("1 frame later");
  });

  it("splits the selection plus its link partner, else everything under the playhead", () => {
    const seq = project().sequence;
    expect(splitTargets(seq, ["c-interview"], 10 * FPS).sort()).toEqual(["c-interview", "c-interview-a"]);
    expect(splitTargets(seq, [], 13 * FPS).sort()).toEqual(["c-interview", "c-interview-a", "c-music", "c-product"]);
  });

  it("waveform is deterministic per asset", () => {
    expect(waveform("m-music", 0, 8)).toEqual(waveform("m-music", 0, 8));
    expect(waveform("m-music", 0, 8)).not.toEqual(waveform("m-interview", 0, 8));
    expect(waveform("m-music", 4, 4)).toEqual(waveform("m-music", 0, 8).slice(4));
  });
});

describe("placement", () => {
  it("lifts new picture to the first free video track above an occupied V1", () => {
    const p = project();
    const t = chooseTrack(p.sequence, "video", 4 * FPS, 5 * FPS, "t-v1");
    expect(t?.ref).toBe("V2");
    // V2 is busy at 13 s, nothing above it: stays on the hovered track.
    expect(chooseTrack(p.sequence, "video", 13 * FPS, 14 * FPS, "t-v1")?.ref).toBe("V1");
    expect(chooseTrack(p.sequence, "video", 0, 10, "t-a1")).toBeNull();
    expect(chooseTrack(p.sequence, "audio", 0, 10)?.ref).toBe("A1");
  });

  it("explains what a drop covers", () => {
    const p = project();
    expect(placementConsequence(p.sequence, p.media, "t-v2", 8 * FPS, 10 * FPS)).toBe("Shows over interview-b.mp4. Its sound keeps playing.");
    expect(placementConsequence(p.sequence, p.media, "t-v2", 4 * FPS, 5 * FPS)).toBe("Shows over street.mov.");
    expect(placementConsequence(p.sequence, p.media, "t-v2", 0, 2 * FPS)).toBe("Covers part of Title on V2.");
  });

  it("inserts a linked sound clip for video with audio", () => {
    const p = project();
    const interview = p.media.find((m) => m.id === "m-interview")!;
    const ops = insertOps(p.sequence, interview, "t-v2", 0, 0, 60);
    expect(ops).toHaveLength(2);
    let seq = p.sequence;
    for (const op of ops) seq = applyEdit(seq, op, () => 72 * FPS);
    const added = seq.clips.slice(-2);
    expect(added.map((c) => c.trackId)).toEqual(["t-v2", "t-a1"]);
    expect(added[0]!.linkId).toBeDefined();
    expect(added[0]!.linkId).toBe(added[1]!.linkId);
    const product = p.media.find((m) => m.id === "m-product")!;
    expect(insertOps(p.sequence, product, "t-v2", 0, 0, 60)).toHaveLength(1);
  });
});
