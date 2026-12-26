import { describe, expect, it } from "vitest";
import { groupKey, joined, workOf } from "../agentWork";
import type { MediaAsset, Sequence } from "../types";

const media = [{ id: "raw", name: "raw.mp4" }, { id: "voice", name: "voice.wav" }] as unknown as MediaAsset[];
const tracks = [{ id: "v1", ref: "V1" }, { id: "a1", ref: "A1" }];
const clip = (id: string, start: number, duration: number, more: object = {}) => ({ id, trackId: "v1", assetId: "raw", start, sourceIn: 0, duration, ...more });
const text = (id: string, words: string, start: number, end: number, more: object = {}) => ({ id, kind: "text", words, start, end, x: 0, y: 0, opacity: 100, ...more });
const film = (clips: object[], layers: object[] = [], more: object = {}) => ({ fps: 30, frame: {}, tracks, clips, layers, ...more }) as unknown as Sequence;
const work = (from: Sequence, to: Sequence) => workOf(from, structuredClone(to), media);
const says = (from: Sequence, to: Sequence) => work(from, to)?.says;

describe("what an agent's change did", () => {
  it("is nothing when only the objects are new", () => {
    const now = film([clip("a", 0, 90)], [text("t", "Hello", 0, 60)]);
    expect(work(now, now)).toBeNull();
  });

  it("lights up all of what is new or elsewhere, and leaves an outline where it was", () => {
    const from = film([clip("a", 0, 90)], [text("t", "Hello", 300, 360)]);
    const added = work(from, film([clip("a", 0, 90)], [text("t", "Hello", 300, 360), text("u", "Counter", 600, 660)]))!;
    expect(added.says).toBe("added “Counter”");
    expect([...added.marks]).toEqual([["u", {}]]);
    expect(added.span).toEqual([600, 660]);
    const moved = work(from, film([clip("a", 0, 90)], [text("t", "Hello", 318, 378)]))!;
    expect(moved.says).toBe("moved “Hello” 0.6 s later");
    expect([...moved.marks]).toEqual([["t", {}]]);
    expect(moved.traces).toEqual([{ of: "t", start: 300, end: 360 }]);
  });

  it("says that a clip goes faster, not that it was trimmed", () => {
    const after = work(film([clip("a", 0, 90)]), film([clip("a", 0, 45, { speed: 2 })]))!;
    expect(after.says).toBe("changed how fast “raw.mp4” goes");
    expect([...after.marks]).toEqual([["a", {}]]);
    expect(says(film([clip("a", 0, 90)]), film([clip("a", 0, 90, { speed: -1, sourceIn: 90 })]))).toBe("changed how fast “raw.mp4” goes");
  });

  it("lights up only the part that is new, and outlines the part that is gone", () => {
    const from = film([clip("a", 30, 90, { sourceIn: 60 })]);
    const longer = work(from, film([clip("a", 30, 111, { sourceIn: 60 })]))!;
    expect(longer.says).toBe("made “raw.mp4” 0.7 s longer");
    expect(longer.marks.get("a")).toEqual({ parts: [[90, 111]] });
    const earlier = work(from, film([clip("a", 15, 105, { sourceIn: 45 })]))!;
    expect(earlier.marks.get("a")).toEqual({ parts: [[0, 15]] });
    const shorter = work(from, film([clip("a", 30, 75, { sourceIn: 60 })]))!;
    expect(shorter.says).toBe("made “raw.mp4” 0.5 s shorter");
    expect(shorter.marks.size).toBe(0);
    expect(shorter.traces).toEqual([{ of: "a", start: 105, end: 120 }]);
    expect(shorter.ids).toEqual(["a"]);
  });

  it("outlines only what a moved clip left bare, and all of it where it left its track", () => {
    const from = film([clip("a", 100, 90)]);
    expect(work(from, film([clip("a", 120, 90)]))!.traces).toEqual([{ of: "a", start: 100, end: 120 }]);
    expect(work(from, film([clip("a", 80, 90)]))!.traces).toEqual([{ of: "a", start: 170, end: 190 }]);
    expect(work(from, film([clip("a", 400, 90)]))!.traces).toEqual([{ of: "a", start: 100, end: 190 }]);
    expect(work(from, film([clip("a", 100, 90, { trackId: "a1" })]))!.traces).toEqual([{ of: "a", start: 100, end: 190 }]);
    // Earlier, and longer than to its old end: nothing is bare.
    expect(work(from, film([clip("a", 80, 150)]))!.traces).toEqual([]);
  });

  it("calls a picture and its sound one thing", () => {
    const pair = (start: number) => film([clip("p", start, 60, { linkId: "l" }), clip("s", start, 60, { linkId: "l", trackId: "a1" })]);
    expect(says(pair(0), pair(60))).toBe("moved “raw.mp4” 2 s later");
    expect(says(film([]), pair(0))).toBe("added “raw.mp4”");
    // Its sound alone going isn't the clip going.
    expect(says(pair(0), film([clip("p", 0, 60, { linkId: "l" })]))).toBe("changed “raw.mp4”");
  });

  it("tells a cut from a new clip, and says what a cut took out", () => {
    const from = film([clip("a", 0, 300)]);
    const two = work(from, film([clip("a", 0, 90), clip("b", 90, 210, { sourceIn: 90 })]))!;
    expect(two.says).toBe("cut “raw.mp4” in two");
    expect(two.span).toEqual([90, 90]);
    expect(two.marks.size).toBe(0);
    expect(two.traces).toEqual([{ of: "a", start: 90, end: 90, cut: true }]);
    expect(says(from, film([clip("a", 0, 90), clip("b", 90, 174, { sourceIn: 126 })]))).toBe("cut 1.2 s out of “raw.mp4”");
    // The same footage once more, with the first as it was, is a new clip.
    expect(says(from, film([clip("a", 0, 300), clip("b", 300, 90)]))).toBe("added “raw.mp4”");
  });

  it("lights up only the keys that are new or not as they were", () => {
    const key = (at: number, value: number) => ({ at, value, ease: "linear" });
    const keyed = (...keys: object[]) => film([clip("a", 0, 90, { keyframes: [{ property: "scale", keys }] })]);
    const moved = work(keyed(key(0, 100), key(30, 120)), keyed(key(0, 100), key(45, 120)))!;
    expect(moved.says).toBe("changed how “raw.mp4” moves");
    expect(moved.marks.get("a")).toEqual({ keys: [45] });
    const layer = (at: number) => film([], [text("t", "Hello", 300, 360, { keys: { opacity: [300, at] }, animation: [{ at, what: "fades" }] })]);
    expect(work(layer(320), layer(330))!.marks.get("t")).toEqual({ keys: [30] });
  });

  it("lights up the word that arrives at another time, and all of a text whose words now come one by one", () => {
    const at = (arrives?: number[]) => film([], [text("t", "one two three", 0, 90, arrives ? { arrives } : {})]);
    expect(work(at([0, 10, 20]), at([0, 15, 20]))!.marks.get("t")).toEqual({ keys: [15] });
    expect(work(at(), at([0, 15, 20]))!.marks.get("t")).toEqual({});
  });

  it("finds a group's own keys by the group, and doesn't light up what is in it", () => {
    const layers = [text("a", "One", 0, 60, { group: "Page" }), text("b", "Two", 0, 60, { group: "Page", y: 200 })];
    const at = (value: number) => film([], layers, { layerGroups: [{ path: "Page", keyframes: [{ property: "scale", keys: [{ at: 12, value, ease: "linear" }] }] }] });
    const now = work(at(1), at(2))!;
    expect([...now.marks]).toEqual([[groupKey("Page"), { keys: [12] }]]);
    expect(now.says).toBe("changed how “Page” moves");
  });

  it("says how much louder, and lights up only where", () => {
    const at = (gains: object[], gainDb = 0) => film([clip("s", 0, 300, { trackId: "a1", assetId: "voice", levels: { gains, fadeIn: 0, fadeOut: 0, gainDb } })]);
    const part = work(at([]), at([{ id: "g", offset: 2, duration: 4, gainDb: 3, ramp: 0.1 }]))!;
    expect(part.says).toBe("made “voice.wav” 3 dB louder");
    expect(part.marks.get("s")).toEqual({ level: true, parts: [[60, 180]] });
    expect(part.span).toEqual([60, 180]);
    expect(says(at([]), at([], -4.5))).toBe("made “voice.wav” 4.5 dB quieter");
    const keyed = film([clip("s", 0, 300, { trackId: "a1", assetId: "voice", levels: { gains: [], fadeIn: 0, fadeOut: 0, gainDb: 0, keys: [{ at: 1, db: -9, ease: "linear" }] } })]);
    expect(work(at([]), keyed)!.marks.get("s")).toEqual({ level: true });
    expect(says(at([]), keyed)).toBe("changed how loud “voice.wav” is");
  });

  it("lights up the sound of a track made louder, by its name, and says what else happened to a track", () => {
    const on = (id: string, start: number) => clip(id, start, 60, { trackId: "a1", assetId: "voice" });
    const at = (more: object, all: object = {}) => film([on("s", 30), on("t", 200), clip("p", 0, 90)], [], { tracks: [tracks[0], { ...tracks[1], ...more }], ...all });
    const now = workOf(at({}), at({ gainDb: -3 }), media, () => "Music")!;
    expect(now.says).toBe("made “Music” 3 dB quieter");
    expect([...now.marks]).toEqual([["s", { level: true }], ["t", { level: true }]]);
    expect(now.span).toEqual([30, 260]);
    expect([now.spans!.get("t"), now.ids]).toEqual([{ start: 200, end: 260 }, ["track:a1", "s", "t"]]);
    expect(says(at({ muted: false }), at({ muted: true }))).toBe("muted A1");
    expect(says(at({ locked: true }), at({ locked: false }))).toBe("unlocked A1");
    expect(says(at({}), at({}, { masterGainDb: 2 }))).toBe("made the whole film 2 dB louder");
  });

  it("counts many at once, and says at most two things", () => {
    const at = (by: number) => [0, 1, 2].map((i) => clip(`c${i}`, 100 * i + by, 50));
    expect(says(film(at(0)), film(at(-6)))).toBe("moved 3 clips 0.2 s sooner");
    expect(says(film(at(0)), film([...at(0).slice(1), clip("n", 900, 30)]))).toBe("changed “raw.mp4”");
    expect(says(film(at(0)), film([...at(0), clip("n", 900, 30, { assetId: "voice" }), clip("m", 960, 30, { assetId: "voice" })]))).toBe("added 2 clips");
    const busy = film([clip("c0", 0, 80), clip("c1", 130, 50), clip("n", 900, 30, { assetId: "voice" })]);
    expect(says(film(at(0)), busy)).toBe("changed 4 clips");
  });

  it("names a word put into a group that was there, and what is taken out", () => {
    const [one, two] = [text("a", "One", 0, 60, { group: "Page" }), text("b", "Two", 0, 60, { group: "Page", y: 200 })];
    expect(says(film([], [one]), film([], [one, two]))).toBe("added “Two” to “Page”");
    expect(says(film([], [one, two]), film([], [one]))).toBe("took “Two” out of “Page”");
    const gone = work(film([], [one, two]), film([]))!;
    expect(gone.says).toBe("took out “Page”");
    expect(gone.traces.map((t) => t.name)).toEqual(["One", "Two"]);
  });

  it("doesn't take a layer that lasts to the film's end for changed when the film gets longer", () => {
    const open = (end: number) => text("t", "Logo", 0, end, { open: true });
    expect(says(film([clip("a", 0, 90)], [open(90)]), film([clip("a", 0, 120)], [open(120)]))).toBe("made “raw.mp4” 1 s longer");
  });

  it("says when it was something that isn't a piece", () => {
    const now = work(film([clip("a", 0, 90)]), film([clip("a", 0, 90)], [], { target: 60 }))!;
    expect(now.says).toBe("changed the film’s settings");
    expect(now.span).toBeUndefined();
  });
});

it("joins what two changes lit up of one piece", () => {
  expect(joined(undefined, { keys: [1] })).toEqual({ keys: [1] });
  expect(joined({}, { keys: [1] })).toEqual({});
  expect(joined({ parts: [[0, 5]] }, {})).toEqual({});
  expect(joined({ keys: [1, 2] }, { keys: [2, 9] })).toEqual({ keys: [1, 2, 9] });
  expect(joined({ parts: [[0, 5]] }, { parts: [[20, 30], [4, 8]] })).toEqual({ parts: [[0, 8], [20, 30]] });
  expect(joined({ parts: [[0, 5]] }, { keys: [3] })).toEqual({});
  expect(joined({ level: true, parts: [[0, 5]] }, { level: true, parts: [[9, 12]] })).toEqual({ level: true, parts: [[0, 5], [9, 12]] });
  expect(joined({ level: true, parts: [[0, 5]] }, { level: true })).toEqual({ level: true });
  expect(joined({ level: true }, { parts: [[0, 5]] })).toEqual({});
});

it("says nothing of the times of a caption's words until it follows them", () => {
  const said = (words: number[], look?: string) => film([], [], { captions: { id: "cc", style: look ? { look } : {}, cues: [{ id: "q", start: 0, end: 60, text: "One two", words }] } });
  expect(work(said([0, 20]), said([0, 30]))).toBeNull();
  expect(work(said([0, 20], "pop"), said([0, 30], "pop"))?.says).toMatch(/One two|caption/);
});
