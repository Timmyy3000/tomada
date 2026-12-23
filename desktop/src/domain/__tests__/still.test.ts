import { describe, expect, it } from "vitest";
import { demoProject } from "../../adapter/fixtures";
import { clampTrim, insertOps } from "../../features/timeline/editMath";
import { picturesAt } from "../../features/viewer/playback";
import { applyEdit } from "../edits";
import type { Clip, MediaAsset, Sequence } from "../types";

/* An image on the timeline: a clip without an end of its own (docs/pictures.md). */

const photo: MediaAsset = { id: "photo", name: "photo.jpg", kind: "image", duration: 150, width: 1920, height: 1080, hasAudio: false, status: "ready", addedAt: 0 };
const FAR = 100_000;
/** The image alone on its track, at 10 s for 5 s, with a scale key at its start. */
function film(): { seq: Sequence; clip: Clip } {
  const base = demoProject().sequence;
  const empty = { ...base, clips: [] };
  const placed = insertOps(empty, photo, 300, 0, photo.duration);
  if (!placed.ok) throw new Error(placed.reason);
  const seq = applyEdit(empty, placed.op, () => photo.duration);
  const keyed = { ...seq.clips[0]!, keyframes: [{ target: { property: "scale" as const }, keys: [{ at: 0, value: 100 }] }] } as unknown as Clip;
  return { seq: { ...seq, clips: [keyed] }, clip: keyed };
}
const trim = (seq: Sequence, edge: "start" | "end", delta: number) => applyEdit(seq, { type: "trim", clipId: seq.clips[0]!.id, edge, delta }, () => photo.duration).clips[0]!;

describe("an image clip", () => {
  it("is placed whole, for five seconds, with no sound beside it", () => {
    const { seq, clip } = film();
    expect(seq.clips).toHaveLength(1);
    expect(clip).toMatchObject({ start: 300, duration: 150, sourceIn: 0, still: true, framing: "fit" });
  });

  it("goes on for as long as it is wanted, on either side, and its keys stay where they are in the film", () => {
    const { seq, clip } = film();
    expect(trim(seq, "end", FAR)).toMatchObject({ start: 300, duration: 150 + FAR, sourceIn: 0 });
    const longer = trim(seq, "start", -200);
    expect(longer).toMatchObject({ start: 100, duration: 350, sourceIn: 0 });
    expect(longer.keyframes![0]!.keys[0]!.at).toBe(200);
    expect(trim(seq, "start", -FAR)).toMatchObject({ start: 0, duration: 450 });
    expect(trim(seq, "start", FAR)).toMatchObject({ start: 449, duration: 1, sourceIn: 0 });
    // What the pointer shows on the way is what the edit does.
    expect([clampTrim(clip, "end", FAR, 150), clampTrim(clip, "start", -200, 150), clampTrim(clip, "start", -FAR, 150)]).toEqual([FAR, -200, -300]);
  });

  it("is the same picture in both halves of a split", () => {
    const { seq, clip } = film();
    const { clips } = applyEdit(seq, { type: "split", clipIds: [clip.id], at: 350 }, () => photo.duration);
    expect(clips.map((c) => [c.start, c.duration, c.sourceIn, c.still])).toEqual([[300, 50, 0, true], [350, 100, 0, true]]);
  });

  it("hides what is under it only where it is solid", () => {
    const { seq, clip } = film();
    const under: Clip = { id: "under", trackId: "low", assetId: "video", start: 0, sourceIn: 0, duration: 900 };
    const video: MediaAsset = { ...photo, id: "video", kind: "video" };
    const track = seq.tracks.find((t) => t.id === clip.trackId)!;
    const both: Sequence = { ...seq, tracks: [track, { ...track, id: "low", ref: "V0" }], clips: [{ ...clip, framing: "fit" }, under] };
    const shown = (asset: MediaAsset) => picturesAt(both, [asset, video], 320).map((l) => l.clip.id);
    expect(shown(photo)).toEqual([clip.id]);
    expect(shown({ ...photo, clear: true })).toEqual(["under", clip.id]);
  });

  it("goes by the clip, not its file, for a video with transparency", () => {
    const { seq, clip } = film();
    const track = seq.tracks.find((t) => t.id === clip.trackId)!;
    const video: MediaAsset = { ...photo, id: "video", kind: "video" };
    const of = (clear: object) => {
      const under: Clip = { id: "under", trackId: "low", assetId: "video", start: 0, sourceIn: 0, duration: 900 };
      const both: Sequence = { ...seq, tracks: [track, { ...track, id: "low", ref: "V0" }], clips: [{ ...under, id: "over", trackId: track.id, ...clear }, under] };
      return picturesAt(both, [video], 320).map((l) => l.clip.id);
    };
    expect(of({ clear: true })).toEqual(["under", "over"]);
    expect(of({})).toEqual(["over"]);
  });
});
