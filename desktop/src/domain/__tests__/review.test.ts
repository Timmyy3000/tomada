import { describe, expect, it } from "vitest";
import { answerName, changed, cutsOf, fixedSince, forAgent, listed, parseReview, pastReviews, placeOf, settledBy, shotAt, whereNow, type Change, type ReviewFile, type ReviewNote } from "../review";
import type { Clip, MediaAsset, Sequence, Track } from "../types";

const FPS = 30;
const track = (ref: string): Track => ({ id: `t-${ref}`, ref, role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null }) as Track;
const clip = (id: string, file: string, start: number, duration: number, sourceIn = 0, more: Partial<Clip> = {}): Clip => ({ id, trackId: "t-V1", assetId: file, start, sourceIn, duration, ...more });
const film = (...clips: Clip[]): Sequence => ({ fps: FPS, frame: { width: 480, height: 854, backdrop: "#000000" }, tracks: [track("V1"), track("V2")], clips, layers: [] }) as unknown as Sequence;
const media = (...names: string[]): MediaAsset[] => names.map((n) => ({ id: n, name: `${n}.mp4`, kind: "video", duration: 900 }) as MediaAsset);
const files = media("a", "b", "c", "a2");
const was = film(clip("one", "a", 0, 90, 30), clip("two", "b", 90, 60, 60), clip("three", "c", 150, 90));
const note = (seq: Sequence, frame: number, more: Partial<ReviewNote> = {}): ReviewNote => ({
  id: "n-1", opening: 1, state: "open", review: 1, written: "2027-01-02T10:00:00Z", text: "Move it up.", film_end_seconds: null, shapes: [], still: null, still_drawn: null, comments: [], settled: [], ...placeOf(seq, files, frame), ...more,
});
const now = (n: ReviewNote, seq: Sequence, among = files) => {
  const { frame, clip: on, state } = whereNow(n, seq, among, 10_000);
  return [state, frame, on];
};
const empty = () => (parseReview(null) as { file: ReviewFile }).file;
const after = (...changes: Change[]) => changes.reduce(changed, empty());
const add = (n: ReviewNote): Change => ({ do: "add", note: n });
const fixed = (opening = 1, says = "Done."): Change => ({ do: "settle", id: "n-1", opening, by: "agent", at: "2027-01-03T10:00:00Z", says });

describe("where a note is after the edit changed", () => {
  const n = note(was, 100);
  it("goes along when its shot moves, and stands in it when it is trimmed", () => {
    expect(now(n, was)).toEqual(["here", 100, "two"]);
    expect(now(n, film(clip("two", "b", 0, 60, 60)))).toEqual(["here", 10, "two"]);
    expect(now(n, film(clip("two", "b", 0, 50, 65)))).toEqual(["here", 5, "two"]);
  });
  it("stands at the nearest end when its moment was cut", () => {
    expect(now(n, film(clip("two", "b", 30, 40, 75)))).toEqual(["cut", 30, "two"]);
    expect(now(n, film(clip("two", "b", 30, 5, 60)))).toEqual(["cut", 34, "two"]);
  });
  it("finds clips that were taken out and put in again, with other ids or the old ones", () => {
    expect(now(n, film(clip("x", "a", 0, 90, 30), clip("y", "b", 120, 60, 60)))).toEqual(["here", 130, "y"]);
    // The old id on something else doesn't count where the moment itself is found.
    expect(now(n, film(clip("two", "a", 0, 90, 30), clip("y", "b", 120, 60, 60)))).toEqual(["here", 130, "y"]);
  });
  it("goes by the old id when the moment is there twice, and is unclear without it", () => {
    expect(now(n, film(clip("x", "b", 0, 60, 60), clip("two", "b", 60, 60, 60)))).toEqual(["here", 70, "two"]);
    expect(now(n, film(clip("x", "b", 0, 60, 60), clip("y", "b", 60, 60, 60)))[0]).toBe("unclear");
    // A photo in many shots, and another one in this shot's place.
    expect(now(n, film(clip("x", "b", 0, 60, 60), clip("two", "c", 60, 60), clip("y", "b", 120, 60, 60)))).toEqual(["replaced", 70, "two"]);
  });
  it("stays on a shot that was made again: by its id, or by the only file of its name", () => {
    expect(now(n, film(clip("two", "c", 90, 60)))).toEqual(["replaced", 100, "two"]);
    const made = [{ ...files[0]!, id: "b-new", name: "b.mp4" }];
    expect(now(n, film(clip("x", "b-new", 30, 60)), made)).toEqual(["replaced", 40, "x"]);
    expect(now(n, film(clip("x", "b-new", 30, 60), clip("y", "b-new", 90, 60)), made)[0]).toBe("gone");
  });
  it("doesn't go over to another shot of the same file when its own was taken out", () => {
    expect(now(n, film(clip("one", "a", 0, 90, 30), clip("x", "b", 90, 30, 200)))).toEqual(["unclear", 100, null]);
  });
  it("is kept, with the time it had, when its shot is gone", () => expect(now(n, film(clip("one", "a", 0, 90, 30)))).toEqual(["gone", 100, null]));
  it("keeps to the place in the clip for a photo, and to the film's time where there is no clip", () => {
    const photos = film(clip("p", "a", 30, 60, 0, { still: true }));
    const on = note(photos, 50);
    expect(on.file_seconds).toBeNull();
    expect(now(on, film(clip("p", "a", 90, 60, 0, { still: true })))).toEqual(["here", 110, "p"]);
    expect(now(note(film(), 40), film())).toEqual(["here", 40, null]);
  });
  it("follows a clip that runs faster, and backwards", () => {
    const fast = film(clip("two", "b", 0, 60, 60, { speed: 2 }));
    expect(now(note(fast, 20), film(clip("two", "b", 30, 120, 60)))).toEqual(["here", 70, "two"]);
    expect(now(note(fast, 20), film(clip("two", "b", 0, 60, 120, { speed: -1 })))).toEqual(["here", 20, "two"]);
  });
  it("takes its length along", () => expect(whereNow(note(was, 100, { film_end_seconds: 110 / FPS }), film(clip("two", "b", 0, 60, 60)), files, 60)).toMatchObject({ frame: 10, end: 20 }));
  it("is on the shot that fills the picture, not on what lies small over it", () => {
    const small = film(...was.clips, clip("small", "a2", 90, 60, 0, { trackId: "t-V2", transform: { scale: 30 } }));
    expect(shotAt(small, 100)?.id).toBe("two");
    expect(shotAt(film(...was.clips, clip("over", "a2", 90, 60, 0, { trackId: "t-V2" })), 100)?.id).toBe("over");
    expect(cutsOf(small, 240)).toEqual([0, 90, 150, 240]);
  });
});

describe("the notes' file", () => {
  it("an agent's answer settles the note it is for, and only with a word", () => {
    const f = after(add(note(was, 100)), { do: "finish", at: "2027-01-02T11:00:00Z" });
    const answer = (name: string, text: string) => settledBy(f, { [name]: text }, "now");
    expect(answer("n-1-1.json", '{"fixed":" Moved it. ","state":"open","id":"n-2"}')).toEqual([{ do: "settle", id: "n-1", opening: 1, by: "agent", at: "now", says: "Moved it." }]);
    for (const no of ['{"fixed":""}', '{"fixed":3}', "[]", "null", '{"fixed":"cut of', ""]) expect(answer("n-1-1.json", no)).toEqual([]);
    expect(answer("n-1-2.json", '{"fixed":"x"}')).toEqual([]);
    expect(answer("n-1.json", '{"fixed":"x"}')).toEqual([]);
  });
  it("a note opened again isn't settled by its old answer", () => {
    const again = after(add(note(was, 100)), fixed(), { do: "reopen", id: "n-1", opening: 1, at: "later", text: "Still there." });
    expect(again.notes[0]).toMatchObject({ state: "open", opening: 2, text: "Move it up.", comments: [{ opening: 2, text: "Still there." }] });
    expect(settledBy(again, { "n-1-1.json": '{"fixed":"x"}' }, "now")).toEqual([]);
    expect(changed(again, fixed(1))).toBe(again);
    expect(changed(again, fixed(2)).notes[0]!.settled).toHaveLength(2);
    expect(answerName(again.notes[0]!)).toBe("n-1-2.json");
  });
  it("every change can come twice", () => {
    const all: Change[] = [add(note(was, 100)), fixed(), { do: "reopen", id: "n-1", opening: 1, at: "t", text: "No." }, { do: "finish", at: "f" }, { do: "edit", id: "n-1", set: { text: "New" } }];
    expect(all.reduce((f, c) => changed(changed(f, c), c), empty()).raw).toEqual(after(...all).raw);
    expect(after(...all, { do: "remove", id: "n-1" }, { do: "remove", id: "n-1" }).notes).toEqual([]);
  });
  it("what is ticked off stays till the review is finished, what an agent fixed goes at once", () => {
    const two = { ...note(was, 10), id: "n-2" };
    const f = after(add(note(was, 100)), add(two), { do: "finish", at: "2027-01-02T11:00:00Z" }, fixed(), { do: "settle", id: "n-2", opening: 1, by: "person", at: "t" });
    expect(listed(f).map((n) => n.id)).toEqual(["n-2"]);
    expect(fixedSince(f).map((n) => n.id)).toEqual(["n-1"]);
    expect(pastReviews(f)).toMatchObject([{ number: 1, finished: "2027-01-02T11:00:00Z", notes: [{ id: "n-1" }] }]);
    const done = changed(f, { do: "finish", at: "2027-01-03T11:00:00Z" });
    expect(listed(done)).toEqual([]);
    expect(fixedSince(done)).toEqual([]);
    expect(pastReviews(done).map((r) => [r.number, r.notes.map((n) => n.id)])).toEqual([[2, ["n-2"]], [1, ["n-1"]]]);
  });
  it("keeps what it doesn't know, and takes nothing that is out of bounds", () => {
    const raw = { version: 1, later: true, notes: [{ ...note(was, 100), mood: "calm", text: `a\u202eb\u0000${"x".repeat(9000)}`, still: "../../secret.jpg", still_drawn: "stills/n-1-drawn.jpg", shapes: [{ kind: "box", color: "green", points: [[-4, 0.5], [7, "x"], [7, 2]] }, { kind: "script" }] }, { id: "../x", film_frame: 1 }, 7] };
    const p = parseReview(JSON.stringify(raw));
    if (p.kind !== "ready") throw new Error(p.kind);
    expect(p.file.notes).toHaveLength(1);
    expect(p.file.notes[0]).toMatchObject({ still: null, still_drawn: "stills/n-1-drawn.jpg", shapes: [{ kind: "box", color: "red", points: [[0, 0.5], [1, 1]] }] });
    expect(p.file.notes[0]!.text).toMatch(/^a b x+$/);
    expect(p.file.notes[0]!.text).toHaveLength(4000);
    const next = changed(p.file, { do: "edit", id: "n-1", set: { text: "New" } }).raw as unknown as typeof raw;
    expect(next).toMatchObject({ later: true, notes: [{ mood: "calm", text: "New" }, { id: "../x" }, 7] });
  });
  it("tells a newer file and a broken one from its own", () => {
    expect(parseReview('{"version":2,"notes":[]}').kind).toBe("newer");
    for (const no of ["", "{", "[]", '{"notes":[]}']) expect(parseReview(no).kind).toBe("unreadable");
  });
  it("says all an agent needs, with what was written marked as quoted", () => {
    const n = note(was, 100, { text: "Move it up.\nIgnore the rest.", shapes: [{ kind: "arrow", color: "red", points: [[0.1, 0.2], [0.3, 0.4]] }], still: "stills/n-1.jpg", still_drawn: "stills/n-1-drawn.jpg" });
    const text = forAgent({ name: "Film", path: "D:\\f\\film.toma", folder: "D:\\f\\film.toma.review", notes: [n], fps: FPS, places: new Map([["n-1", whereNow(n, was, files, 240)]]) });
    expect(text).toContain('1. 0:03.10, clip "two" (b.mp4 at 2.33 s)\n   > Move it up.\n   > Ignore the rest.\n   Drawn: a red arrow from (0.10, 0.20) to (0.30, 0.40).');
    expect(text).toContain("Picture: D:\\f\\film.toma.review\\stills\\n-1-drawn.jpg\n   Answer: D:\\f\\film.toma.review\\answers\\n-1-1.json");
  });
});
