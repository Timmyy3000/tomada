import { describe, expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { applyEdit } from "../../../domain/edits";
import type { Clip, Sequence } from "../../../domain/types";
import { fitRows, scrollTo, tallRow } from "../timelineMath";
import {
  describeShift,
  insertOps,
  landingText,
  MAX_ROWS_PER_KIND,
  nextRow,
  planInsert,
  planMove,
  planPlacement,
  type MovePlan,
  type Placement,
  moveDelta,
  moveLabel,
  placementConsequence,
  splitPlan,
  splitTargets,
  trimDelta,
  type DragContext,
} from "../editMath";
import { byHow, clock, movedBy, spanOf, trimmedTo } from "../names";
import { rulerSteps, scrollForZoom, timelineScale, timeToX, xToTime, tickLabelLeft, TRACK_AREA_LEFT, trimZoneWidth } from "../timelineMath";

const FPS = 30;
const project = () => demoProject();
/**
 * The demo without its Title, still and music bed, and without A2: street, interview and beach
 * on V1, product on V2, the interview's sound on A1. The placement and move cases are written
 * against these three rows, where V2 is free outside 0:12 to 0:20 and no A2 exists yet.
 */
const threeRows = () => {
  const p = demoProject();
  const clips = p.sequence.clips.filter((c) => !["c-title", "c-still", "c-music"].includes(c.id));
  return { ...p, sequence: { ...p.sequence, tracks: p.sequence.tracks.filter((t) => t.id !== "t-a2"), clips } };
};
const ctx = (over: Partial<DragContext> = {}): DragContext => {
  const p = project();
  return { seq: p.sequence, media: p.media, playhead: 12 * FPS, snapping: true, threshold: 8, ...over };
};

it("says times to the frame, and by how much", () => {
  expect([0, 45 * FPS + 18, 3725 * FPS + 3].map((f) => clock(f, FPS))).toEqual(["0:00.00", "0:45.18", "1:02:05.03"]);
  expect([0, 1, -12, 36].map((f) => byHow(f, FPS))).toEqual(["0", "+1 frame", "\u221212 frames", "+1.2 s"]);
  expect(movedBy(58 * FPS + 15, 36, FPS)).toEqual({ says: "+1.2 s", detail: "starts 0:58.15" });
  // A later start leaves it shorter, whichever way the edge went.
  expect(trimmedTo("start", 60, 150, 30, FPS)).toEqual({ says: "Starts 0:02.00", detail: "3 s long, \u22121 s" });
  expect(spanOf(180, 0, FPS)).toEqual({ says: "6 s", detail: "0:00.00 to 0:06.00" });
});

describe("ruler math", () => {
  it("puts 0:12 at 37.5% of the usable ruler in Fit and ends the cut inside the right edge", () => {
    const sc = timelineScale(1096, 32 * FPS, 1, FPS);
    // The panel less the track heads and 10 px at its right.
    const wide = 1096 - TRACK_AREA_LEFT - 10;
    expect(sc.usable).toBe(wide);
    expect(sc.pxPerFrame * FPS).toBeCloseTo(wide / 32, 6);
    expect(timeToX(12 * FPS, sc.pxPerFrame) / sc.usable).toBeCloseTo(0.375, 6);
    expect(timeToX(32 * FPS, sc.pxPerFrame)).toBeCloseTo(wide, 6);
  });

  it("fits a short cut to the full width, and an empty timeline to 60 s", () => {
    // A 6.5 s cut ends exactly at the end of the time area: no empty space after the last clip.
    const short = timelineScale(1096, 6.5 * FPS, 1, FPS);
    expect(timeToX(6.5 * FPS, short.pxPerFrame)).toBeCloseTo(short.usable, 6);
    const empty = timelineScale(1096, 0, 1, FPS);
    // With room for all of its last label.
    expect(timeToX(60 * FPS, empty.pxPerFrame)).toBeCloseTo(empty.usable - 18, 0);
    expect(rulerSteps(empty.pxPerFrame * FPS, FPS)).toEqual({ major: 5, minor: 1 });
  });

  it("puts ruler labels on their marks, 10 px past the playhead cap, the last one where it still has room", () => {
    const ps = 30.125;
    expect(tickLabelLeft(4 * ps, 16 * ps, 964)).toBe(0);
    expect(tickLabelLeft(16 * ps, 16 * ps, 964)).toBe(10);
    expect(tickLabelLeft(964, 16 * ps, 964)).toBe(-18);
  });

  it("fits in whole pixels: a fractional panel width never makes the content wider than the panel", () => {
    for (const w of [1095.2, 1095.6, 1095.99, 1384.8, 1817.6, 1100.5, 879.33, 1536.75]) {
      for (const z of [1, 1.37, 2.5, 4]) {
        const sc = timelineScale(w, 32 * FPS, z, FPS);
        expect(Number.isInteger(sc.usable)).toBe(true);
        expect(Number.isInteger(sc.contentWidth)).toBe(true);
        // The scroller content at Fit is TRACK_AREA_LEFT + contentWidth + right inset.
        if (z === 1) expect(TRACK_AREA_LEFT + sc.contentWidth + 10).toBeLessThanOrEqual(w);
      }
      // The same whole-pixel width gives the same scale, so sub-pixel resizes don't re-layout.
      expect(timelineScale(w, 32 * FPS, 1, FPS)).toEqual(timelineScale(Math.floor(w), 32 * FPS, 1, FPS));
    }
  });

  it("round-trips x and time and clamps", () => {
    const sc = timelineScale(1096, 32 * FPS, 4, FPS);
    expect(xToTime(timeToX(361, sc.pxPerFrame), sc.pxPerFrame, 960)).toBe(361);
    expect(xToTime(-50, sc.pxPerFrame, 960)).toBe(0);
    expect(xToTime(1e9, sc.pxPerFrame, 960)).toBe(960);
  });

  it("labels every 5 s with 1 s minor ticks at Fit on a 32 s cut, and single frames up close", () => {
    const sc = timelineScale(1096, 32 * FPS, 1, FPS);
    expect(rulerSteps(sc.pxPerFrame * FPS, FPS)).toEqual({ major: 5, minor: 1 });
    expect(rulerSteps(sc.pxPerFrame * FPS * 8, FPS)).toEqual({ major: 1, minor: 0.25 });
    // At 40 px a frame: every fifth frame has its time, each has a mark.
    expect(rulerSteps(40 * FPS, FPS)).toEqual({ major: 5 / FPS, minor: 1 / FPS });
  });

  it("keeps the playhead at the same screen offset when zooming", () => {
    const before = timelineScale(1096, 960, 1, FPS);
    const after = timelineScale(1096, 960, 2, FPS);
    const scroll = scrollForZoom({ frame: 360, prevPxPerFrame: before.pxPerFrame, nextPxPerFrame: after.pxPerFrame, prevScroll: 0, viewport: 964, contentWidth: after.contentWidth });
    expect(360 * after.pxPerFrame - scroll).toBeCloseTo(360 * before.pxPerFrame, 6);
  });

  it("zoom anchors (decision 11): under the pointer, else the visible playhead, else the left time", () => {
    const base = { prevPxPerFrame: 1, nextPxPerFrame: 2, viewport: 900, contentWidth: 4000 };
    // Pointer at 300 px over frame 500 (scrolled 200): frame 500 stays under it.
    expect(scrollForZoom({ ...base, frame: 0, prevScroll: 200, pointer: 300 })).toBe(500 * 2 - 300);
    // Playhead (frame 600) on screen at 400 px: stays at 400 px.
    expect(scrollForZoom({ ...base, frame: 600, prevScroll: 200 })).toBe(600 * 2 - 400);
    // Playhead out of view (frame 2000): the left edge keeps frame 200.
    expect(scrollForZoom({ ...base, frame: 2000, prevScroll: 200 })).toBe(200 * 2);
  });

  it("hides minor ticks below 4 px apart (decision 12) and keeps labelled ticks at least 70 px apart", () => {
    for (const pps of [0.5, 3, 10, 29.125, 80, 400]) {
      const { major, minor } = rulerSteps(pps, FPS);
      expect(major * pps).toBeGreaterThanOrEqual(70);
      expect(minor === major || minor * pps >= 4).toBe(true);
    }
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
    expect(trimmedTo("end", product.start, product.start + product.duration + shorter.delta, shorter.delta, FPS)).toEqual({ says: "Ends 0:18.00", detail: "6 s long, \u22122 s" });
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

  it("split cuts exactly the selection plus linked partners, into adjacent halves with continuous source", () => {
    const seq = project().sequence;
    const at = 13 * FPS;
    const plan = splitPlan(seq, ["c-interview"], at);
    expect(plan).toEqual({ ids: ["c-interview", "c-interview-a"], skipped: [], reason: null });
    const after = applyEdit(seq, { type: "split", clipIds: plan.ids, at }, () => 72 * FPS);
    // Product is under the playhead too but was not selected: untouched.
    expect(after.clips.filter((c) => c.assetId === "m-product")).toEqual(seq.clips.filter((c) => c.assetId === "m-product"));
    for (const [trackId, id] of [["t-v1", "c-interview"], ["t-a1", "c-interview-a"]] as const) {
      const halves = after.clips.filter((c) => c.trackId === trackId && c.assetId === "m-interview");
      expect(halves).toHaveLength(2); // no hidden original left behind
      const [left, right] = halves as [Clip, Clip];
      expect(left).toMatchObject({ id, start: 6 * FPS, duration: 7 * FPS, sourceIn: 10 * FPS });
      expect(right.start).toBe(at);
      expect(right.start).toBe(left.start + left.duration);
      expect(right.sourceIn).toBe(left.sourceIn + left.duration);
      expect(right.duration).toBe(11 * FPS);
    }
    // The right halves are linked to each other, not to the left halves.
    const rights = after.clips.filter((c) => c.start === at && c.assetId === "m-interview");
    expect(rights[0]!.linkId).toBe(rights[1]!.linkId);
    expect(rights[0]!.linkId).not.toBe("l-int");
  });

  it("a selection not under the playhead splits nothing, and never falls back to other clips", () => {
    const seq = project().sequence;
    // Street (0–6 s) is selected; the playhead at 13 s is over interview and product.
    expect(splitPlan(seq, ["c-street"], 13 * FPS)).toEqual({ ids: [], skipped: [], reason: "Nothing selected is under the playhead." });
    expect(splitPlan(seq, [], 40 * FPS).reason).toBe("Nothing is under the playhead.");
    // A cut exactly on an edge is not inside the clip.
    expect(splitPlan(seq, ["c-interview"], 6 * FPS).ids).toEqual([]);
  });

  it("split skips locked tracks and says which", () => {
    const seq = project().sequence;
    const lockA1 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-a1" ? { ...t, locked: true } : t)) };
    const plan = splitPlan(lockA1, ["c-interview"], 13 * FPS);
    expect(plan.ids).toEqual(["c-interview"]);
    expect(plan.skipped.map((t) => t.ref)).toEqual(["A1"]);
    const lockV2 = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-v2" ? { ...t, locked: true } : t)) };
    expect(splitPlan(lockV2, ["c-product"], 13 * FPS)).toMatchObject({ ids: [], reason: "V2 is locked." });
  });

});

describe("placement", () => {
  const project = threeRows;
  const seqWith = (over: (s: Sequence) => Sequence) => over(project().sequence);
  const asset = (id: string) => project().media.find((m) => m.id === id)!;
  const ok = (p: Placement) => {
    if (!p.ok) throw new Error(p.reason);
    return p;
  };
  const refs = (p: Extract<Placement, { ok: true }>) => Object.fromEntries(Object.entries(p.rows).map(([k, id]) => [k, p.tracks.find((t) => t.id === id)!.ref]));

  it("uses the explicit row when it is free there", () => {
    const p = ok(planPlacement(project().sequence, [{ key: "x", kind: "picture", start: 0, end: 2 * FPS, target: "t-v2" }]));
    expect(refs(p)).toEqual({ x: "V2" });
    expect(p.created).toEqual([]);
  });

  it("goes up for picture to the nearest free row, and creates V3 when none is free", () => {
    const seq = project().sequence;
    // V1 busy at 2–4 s (street), V2 free: lifts to V2.
    expect(refs(ok(planPlacement(seq, [{ key: "x", kind: "picture", start: 2 * FPS, end: 4 * FPS, target: "t-v1" }])))).toEqual({ x: "V2" });
    // V1 and V2 busy at 13 s: a new V3 above V2.
    const p = ok(planPlacement(seq, [{ key: "x", kind: "picture", start: 13 * FPS, end: 14 * FPS, target: "t-v1" }]));
    expect(refs(p)).toEqual({ x: "V3" });
    expect(p.created).toHaveLength(1);
    expect(p.created[0]).toMatchObject({ index: 0, track: { id: "t-v3", ref: "V3", role: "video", initialRole: "video", locked: false, hidden: false } });
    expect(p.tracks.map((t) => t.ref)).toEqual(["V3", "V2", "V1", "A1"]);
  });

  it("goes down for sound and creates A2 below the last sound row", () => {
    const p = ok(planPlacement(project().sequence, [{ key: "s", kind: "sound", start: 10 * FPS, end: 12 * FPS }]));
    expect(refs(p)).toEqual({ s: "A2" });
    expect(p.created[0]!.index).toBe(3);
    // Free A1 is used as the default.
    expect(refs(ok(planPlacement(project().sequence, [{ key: "s", kind: "sound", start: 0, end: 3 * FPS }])))).toEqual({ s: "A1" });
  });

  it("treats clips that touch at an edge as not overlapping", () => {
    // street ends at 6 s and interview starts there; 6–24 s only collides with interview.
    expect(refs(ok(planPlacement(project().sequence, [{ key: "x", kind: "picture", start: 0, end: 6 * FPS, target: "t-v1" }])))).toEqual({ x: "V2" });
    const edge = ok(planPlacement(project().sequence, [{ key: "x", kind: "picture", start: 20 * FPS, end: 24 * FPS, target: "t-v2" }]));
    expect(refs(edge)).toEqual({ x: "V2" }); // product ends at 20 s
    expect(refs(ok(planPlacement(project().sequence, [{ key: "s", kind: "sound", start: 24 * FPS, end: 30 * FPS }])))).toEqual({ s: "A1" });
  });

  it("never targets a locked row, and refuses an explicit locked or wrong-kind row", () => {
    const locked = seqWith((s) => ({ ...s, tracks: s.tracks.map((t) => (t.id === "t-v2" ? { ...t, locked: true } : t)) }));
    // Redirecting from V1 skips locked V2 and makes V3.
    expect(refs(ok(planPlacement(locked, [{ key: "x", kind: "picture", start: 0, end: 30, target: "t-v1" }])))).toEqual({ x: "V3" });
    expect(planPlacement(locked, [{ key: "x", kind: "picture", start: 0, end: 30, target: "t-v2" }])).toEqual({ ok: false, reason: "V2 is locked." });
    expect(planPlacement(locked, [{ key: "x", kind: "picture", start: 0, end: 30, target: "t-a1" }])).toEqual({ ok: false, reason: "A1 holds sound, not pictures." });
  });

  it("refuses with a plain reason at the row limit", () => {
    const full = seqWith((s) => {
      let tracks = s.tracks;
      for (let i = 0; i < MAX_ROWS_PER_KIND - 2; i++) {
        const r = nextRow(tracks, "picture");
        tracks = [...tracks.slice(0, r.index), r.track, ...tracks.slice(r.index)];
      }
      const clips = tracks.filter((t) => t.ref.startsWith("V")).map((t, i) => ({ id: `fill-${i}`, trackId: t.id, assetId: "m-street", start: 0, sourceIn: 0, duration: 60 }));
      return { ...s, tracks, clips: [...s.clips, ...clips] };
    });
    expect(full.tracks.filter((t) => t.ref.startsWith("V"))).toHaveLength(MAX_ROWS_PER_KIND);
    expect(planPlacement(full, [{ key: "x", kind: "picture", start: 0, end: 30, target: "t-v1" }])).toEqual({
      ok: false,
      reason: `No free video track there, and ${MAX_ROWS_PER_KIND} video tracks is the limit.`,
    });
    // Where a row is free it still places.
    expect(planPlacement(full, [{ key: "x", kind: "picture", start: 90, end: 120, target: "t-v1" }]).ok).toBe(true);
  });

  it("places several items without stacking them on each other", () => {
    const p = ok(
      planPlacement(project().sequence, [
        { key: "a", kind: "picture", start: 0, end: 30, target: "t-v2" },
        { key: "b", kind: "picture", start: 10, end: 40, target: "t-v2" },
      ]),
    );
    expect(refs(p)).toEqual({ a: "V2", b: "V3" });
  });

  it("beach repro: Add beach-01.mov at 0:02 lands on V3 with sound on A2, one undo", () => {
    const seq = project().sequence;
    const beach = asset("m-beach");
    const r = insertOps(seq, beach, 2 * FPS, 0, beach.duration, "t-v2");
    if (!r.ok) throw new Error(r.reason);
    expect(r.op.type).toBe("batch");
    const after = applyEdit(seq, r.op, () => 20 * FPS);
    expect(after.tracks.map((t) => t.ref)).toEqual(["V3", "V2", "V1", "A1", "A2"]);
    const added = after.clips.filter((c) => r.clipIds.includes(c.id));
    expect(added.map((c) => c.trackId)).toEqual(["t-v3", "t-a2"]);
    expect(added[0]!.linkId).toBeDefined();
    expect(added[0]!.linkId).toBe(added[1]!.linkId);
    // Every original clip is unchanged.
    expect(after.clips.filter((c) => !r.clipIds.includes(c.id))).toEqual(seq.clips);
    // Source Add (no hovered row) lands the same way.
    const viaAdd = insertOps(seq, beach, 2 * FPS, 0, beach.duration);
    expect(viaAdd.ok && refs(viaAdd.placement)).toEqual({ picture: "V3", sound: "A2" });
  });

  it("explains what a drop covers", () => {
    const p = project();
    expect(placementConsequence(p.sequence, p.media, "t-v2", 8 * FPS, 10 * FPS)).toBe("Shows over interview-b.mp4. Its sound keeps playing.");
    expect(placementConsequence(p.sequence, p.media, "t-v2", 0, 2 * FPS)).toBe("Shows over street.mov.");
    // On a would-be V3 over product.
    const plan = planInsert(p.sequence, asset("m-beach"), 2 * FPS, 20 * FPS, "t-v2");
    if (!plan.ok) throw new Error(plan.reason);
    expect(placementConsequence({ ...p.sequence, tracks: plan.tracks }, p.media, plan.rows.picture!, 2 * FPS, 22 * FPS)).toBe("Shows over product.mp4.");
    expect(landingText(plan, { picture: plan.rows.picture, sound: plan.rows.sound })).toBe("Lands on V3 (new track) · sound on A2 (new track)");
  });

  it("in the full demo, the Title on V2 and the music on A2 count as occupied", () => {
    const p = demoProject();
    expect(placementConsequence(p.sequence, p.media, "t-v2", 0, 2 * FPS)).toBe("Covers part of Title on V2.");
    // 0:00 to 0:02 on V2 is under the Title: a new V3. Sound at 0:10 finds A1 and A2 busy: a new A3.
    expect(refs(ok(planPlacement(p.sequence, [{ key: "x", kind: "picture", start: 0, end: 2 * FPS, target: "t-v2" }])))).toEqual({ x: "V3" });
    const sound = ok(planPlacement(p.sequence, [{ key: "s", kind: "sound", start: 10 * FPS, end: 12 * FPS }]));
    expect(refs(sound)).toEqual({ s: "A3" });
    expect(sound.tracks.map((t) => t.ref)).toEqual(["V2", "V1", "A1", "A2", "A3"]);
  });

  it("inserts a linked sound clip for video with audio; picture-only and audio-only add one clip", () => {
    const p = project();
    const r = insertOps(p.sequence, asset("m-interview"), 0, 0, 60, "t-v2");
    if (!r.ok) throw new Error(r.reason);
    const seq = applyEdit(p.sequence, r.op, () => 72 * FPS);
    const added = seq.clips.slice(-2);
    expect(added.map((c) => c.trackId)).toEqual(["t-v2", "t-a1"]);
    expect(added[0]!.linkId).toBe(added[1]!.linkId);
    const product = insertOps(p.sequence, asset("m-product"), 0, 0, 60, "t-v2");
    expect(product.ok && product.op).toMatchObject({ type: "insert", clip: { trackId: "t-v2" } });
    expect(product.ok && product.op.type === "insert" && product.op.clip.linkId).toBeFalsy();
    const music = insertOps(p.sequence, asset("m-music"), 10 * FPS, 0, 60, "t-a1");
    expect(music.ok && music.op).toMatchObject({ type: "batch", ops: [{ type: "addTrack", track: { ref: "A2" } }, { type: "insert", clip: { trackId: "t-a2" } }] });
  });
});

describe("planned moves", () => {
  const project = threeRows;
  const apply = (seq: Sequence, plan: MovePlan) => {
    if (!plan.ok) throw new Error(plan.reason);
    return applyEdit(seq, plan.op, () => 72 * FPS);
  };
  const at = (seq: Sequence, id: string) => seq.clips.find((c) => c.id === id)!;
  const linked = ["c-interview", "c-interview-a"];

  it("moves linked picture from V1 to V2 with zero time delta; its sound stays on A1 in sync", () => {
    // Make room on V2 under interview first.
    const seq = { ...project().sequence, clips: project().sequence.clips.filter((c) => c.id !== "c-product") };
    const plan = planMove(seq, linked, 0, { clipId: "c-interview", target: "t-v2" });
    expect(plan.ok && plan.changed).toBe(true);
    expect(plan.ok && plan.op).toEqual({ type: "move", clipIds: linked, delta: 0, tracks: { "c-interview": "t-v2" } });
    const after = apply(seq, plan);
    expect(at(after, "c-interview")).toMatchObject({ trackId: "t-v2", start: 6 * FPS });
    expect(at(after, "c-interview-a")).toMatchObject({ trackId: "t-a1", start: 6 * FPS });
  });

  it("keeps the linked sound among tracks of its own role, or on a new one of it", () => {
    // Dialogue on A1, music on A2, more dialogue on A3. A1 is taken where the clip goes.
    const base = project().sequence;
    const sound = (n: number, role: "dialogue" | "music") => ({ ...base.tracks.find((t) => t.id === "t-a1")!, id: `t-a${n}`, ref: `A${n}`, role, initialRole: role });
    const other = { ...at(base, "c-interview-a"), id: "c-voice", start: 24 * FPS, duration: 20 * FPS };
    delete (other as { linkId?: string }).linkId;
    const rows = (...more: ReturnType<typeof sound>[]): Sequence => ({ ...base, tracks: [...base.tracks.filter((t) => t.ref.startsWith("V")), sound(1, "dialogue"), sound(2, "music"), ...more], clips: [...base.clips, other] });
    const moved = (seq: Sequence) => planMove(seq, linked, 4 * FPS, { clipId: "c-interview" });

    const free = moved(rows(sound(3, "dialogue")));
    expect(free.ok && free.tracks["c-interview-a"]).toBe("t-a3");

    const none = moved(rows());
    if (!none.ok) throw new Error(none.reason);
    expect(none.placement.created.filter((r) => r.track.ref.startsWith("A")).map((r) => [r.track.ref, r.track.role])).toEqual([["A3", "dialogue"]]);
    expect(none.tracks["c-interview-a"]).toBe("t-a3");

    // No room for a new one: any free track is better than no move, and the readout names it.
    const full = moved(rows(...[3, 4, 5, 6, 7, 8].map((n) => sound(n, "music"))));
    expect(full.ok && full.tracks["c-interview-a"]).toBe("t-a2");
    // Muted ones are passed over, and taken only when there is no other.
    const mute = (seq: Sequence, ...refs: string[]): Sequence => ({ ...seq, tracks: seq.tracks.map((t) => (refs.includes(t.ref) ? { ...t, muted: true } : t)) });
    const past = moved(mute(rows(sound(3, "dialogue"), sound(4, "dialogue")), "A3"));
    expect(past.ok && past.tracks["c-interview-a"]).toBe("t-a4");
    const eight = [3, 4, 5, 6, 7, 8].map((n) => sound(n, "music"));
    const only = moved(mute(rows(...eight), "A2", "A3", "A4", "A5", "A6", "A7"));
    expect(only.ok && only.tracks["c-interview-a"]).toBe("t-a8");
    // Sound that is muted where it is stays so.
    const silent = moved(mute(rows(sound(3, "dialogue")), "A1"));
    expect(silent.ok && silent.placement.created.filter((r) => r.track.ref.startsWith("A")).map((r) => [r.track.role, r.track.muted])).toEqual([["dialogue", true]]);
    // Put on another role's track by hand, it goes there.
    const byHand = planMove(rows(), linked, 0, { clipId: "c-interview-a", target: "t-a2" });
    expect(byHand.ok && byHand.tracks["c-interview-a"]).toBe("t-a2");
  });

  it("redirects a linked V1→V2 move to a new V3 when V2 is busy, in one op", () => {
    const seq = project().sequence;
    const plan = planMove(seq, linked, 0, { clipId: "c-interview", target: "t-v2" });
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.op).toMatchObject({ type: "batch", ops: [{ type: "addTrack", track: { id: "t-v3" }, index: 0 }, { type: "move", tracks: { "c-interview": "t-v3" } }] });
    const after = apply(seq, plan);
    expect(at(after, "c-interview").trackId).toBe("t-v3");
    expect(at(after, "c-product").trackId).toBe("t-v2");
  });

  it("dragging the sound moves it A1→A2; the picture keeps its row and sync", () => {
    const seq = project().sequence;
    const plan = planMove(seq, linked, 30, { clipId: "c-interview-a", target: "new" });
    const after = apply(seq, plan);
    expect(at(after, "c-interview-a")).toMatchObject({ trackId: "t-a2", start: 6 * FPS + 30 });
    // Picture moved 1 s later on V1 would hit beach at 24 s: redirected up, never stacked.
    const pic = at(after, "c-interview");
    expect(pic.start).toBe(6 * FPS + 30);
    expect(pic.trackId).not.toBe("t-v1");
  });

  it("moves audio-only clips between sound rows", () => {
    const base = project().sequence;
    const seq = { ...base, clips: [...base.clips, { id: "c-music", trackId: "t-a1", assetId: "m-music", start: 25 * FPS, sourceIn: 0, duration: 4 * FPS }] };
    const plan = planMove(seq, ["c-music"], -3 * FPS, { clipId: "c-music", target: "t-a1" });
    // 22–26 s overlaps interview sound on A1: lands on a new A2.
    const after = apply(seq, plan);
    expect(at(after, "c-music")).toMatchObject({ trackId: "t-a2", start: 22 * FPS });
    // A picture row is ignored as a target for sound.
    const toV = planMove(seq, ["c-music"], 0, { clipId: "c-music", target: "t-v1" });
    expect(toV.ok && toV.changed).toBe(false);
  });

  it("a no-op move changes nothing", () => {
    const seq = project().sequence;
    const plan = planMove(seq, linked, 0, { clipId: "c-interview", target: "t-v1" });
    expect(plan.ok && plan.changed).toBe(false);
    expect(apply(seq, plan)).toEqual(seq);
  });

  it("a horizontal move into a neighbour is redirected, not stacked", () => {
    const seq = project().sequence;
    // street 0–6 s nudged 1 frame later touches interview: goes to free V2.
    const plan = planMove(seq, ["c-street"], 1);
    expect(plan.ok && plan.tracks).toEqual({ "c-street": "t-v2" });
  });

  it("a wider selection keeps its rows: a colliding move is refused, a free one moves in time only", () => {
    const { sequence: seq, media } = demoProject();
    const both = ["c-street", "c-product"];
    // 6 s later street (V1, 0:00 to 0:06) would land on the interview; product has room on V2.
    expect(planMove(seq, both, 6 * FPS, undefined, media)).toEqual({ ok: false, reason: "Can’t move: street.mov would overlap interview-b.mp4 on V1." });
    // The hovered row is ignored too: nothing goes to another row.
    expect(planMove(seq, both, 6 * FPS, { clipId: "c-street", target: "new" }, media).ok).toBe(false);
    // Where both have room (1 s later) they move in time only, even with another row hovered.
    const later = planMove(seq, ["c-product", "c-beach"], FPS, { clipId: "c-beach", target: "t-v2" }, media);
    if (!later.ok) throw new Error(later.reason);
    expect(later.tracks).toEqual({});
    expect(later.placement.created).toEqual([]);
    const after = apply(seq, later);
    expect(at(after, "c-product")).toMatchObject({ trackId: "t-v2", start: 13 * FPS });
    expect(at(after, "c-beach")).toMatchObject({ trackId: "t-v1", start: 25 * FPS });
  });

  it("blocks a move onto a locked row or past the row limit", () => {
    const seq = project().sequence;
    const locked = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-v2" ? { ...t, locked: true } : t)) };
    expect(planMove(locked, linked, 0, { clipId: "c-interview", target: "t-v2" })).toEqual({ ok: false, reason: "V2 is locked." });
    let tracks = seq.tracks;
    for (let i = 0; i < MAX_ROWS_PER_KIND - 2; i++) {
      const r = nextRow(tracks, "picture");
      tracks = [...tracks.slice(0, r.index), r.track, ...tracks.slice(r.index)];
    }
    const fill = tracks.filter((t) => t.ref.startsWith("V") && t.id !== "t-v1").map((t, i) => ({ id: `f${i}`, trackId: t.id, assetId: "m-street", start: 0, sourceIn: 0, duration: 40 * FPS }));
    const full = { ...seq, tracks, clips: [...seq.clips, ...fill] };
    const plan = planMove(full, ["c-street"], 0, { clipId: "c-street", target: "new" });
    expect(plan).toEqual({ ok: false, reason: `No free video track there, and ${MAX_ROWS_PER_KIND} video tracks is the limit.` });
  });

  it("applyEdit ignores a move target that is missing or locked", () => {
    const seq = project().sequence;
    const locked = { ...seq, tracks: seq.tracks.map((t) => (t.id === "t-v2" ? { ...t, locked: true } : t)) };
    const after = applyEdit(locked, { type: "move", clipIds: ["c-street"], delta: 0, tracks: { "c-street": "t-v2" } }, () => 999);
    expect(at(after, "c-street").trackId).toBe("t-v1");
    const gone = applyEdit(seq, { type: "move", clipIds: ["c-street"], delta: 0, tracks: { "c-street": "t-nope" } }, () => 999);
    expect(at(gone, "c-street").trackId).toBe("t-v1");
  });

  it("addTrack inserts at its index once", () => {
    const seq = project().sequence;
    const row = nextRow(seq.tracks, "sound");
    const op = { type: "addTrack" as const, track: row.track, index: row.index };
    const once = applyEdit(seq, op, () => 0);
    expect(once.tracks.map((t) => t.ref)).toEqual(["V2", "V1", "A1", "A2"]);
    expect(applyEdit(once, op, () => 0)).toBe(once);
  });
});

describe("trimZoneWidth", () => {
  it("is 6 px, at most a third of the clip, and none under 12 px", () => {
    expect(trimZoneWidth(200)).toBe(6);
    expect(trimZoneWidth(18)).toBe(6);
    expect(trimZoneWidth(15)).toBe(5);
    expect(trimZoneWidth(12)).toBe(4);
    expect(trimZoneWidth(11.9)).toBe(0);
    expect(trimZoneWidth(2)).toBe(0);
  });
});

it("scrolls no further than it takes to show a row, and not at all when it shows", () => {
  expect(scrollTo(100, 200, 120, 150, 6)).toBe(100);
  expect(scrollTo(100, 200, 40, 70, 6)).toBe(34);
  expect(scrollTo(100, 200, 400, 430, 6)).toBe(236);
  expect(scrollTo(100, 200, 0, 30, 6)).toBe(0);
  // Taller than the view: from its top.
  expect(scrollTo(0, 20, 400, 430, 6)).toBe(394);
});

it("makes rows as tall as fits, never too slim for their buttons", () => {
  const usual = [44, 36, 30, 30];
  const tall = (scale: number) => usual.reduce((sum, h) => sum + tallRow(h, scale), 0);
  const scale = fitRows(usual, 300);
  expect(tall(scale)).toBeLessThanOrEqual(300);
  expect(tall(scale)).toBeGreaterThan(290);
  expect(fitRows(usual, 10)).toBe(0.5);
  expect(tallRow(30, 0.5)).toBe(20);
  expect(fitRows(usual, 10_000)).toBe(4);
  expect(fitRows([], 300)).toBe(1);
});
