import { describe, expect, it } from "vitest";
import { applyCaptionOp, captionTrack, cueAt, cuesFromWords, cueTimeProblem, DEFAULT_CAPTION_STYLE, guessedStarts, onColour, parseSrt, placedMiddle, spokenFrom, styleOf } from "../captions";
import { applyEdit } from "../edits";
import type { Cue, Sequence } from "../types";

const seq = (cues: Cue[], locked = false): Sequence => ({
  fps: 30,
  frame: { width: 1920, height: 1080, backdrop: "#000000" },
  tracks: [],
  clips: [],
  captions: { ...captionTrack(cues), ...(locked ? { locked } : {}) },
});
const cue = (id: string, start: number, end: number, text = id): Cue => ({ id, start, end, text });

describe("the spoken word (0.72.0)", () => {
  it("knows when each word was said, and else shares the time by their length", () => {
    expect(cuesFromWords([{ text: "New York", start: 1, end: 1.6 }, { text: "calls.", start: 1.7, end: 2 }], 30)[0]).toMatchObject({ start: 30, words: [0, 0, 21] });
    expect(guessedStarts("Welcome back.", 22 / 15)).toEqual([0, 0.89]);
    // As the engine counts, a thousandth lost in the subtraction and all: its last word is a frame before 650.
    expect(Math.ceil((17.696 + guessedStarts("one two three four five six seven", 22.46 - 17.696).at(-1)!) * 30)).toBe(649);
    // Never backwards, however it was heard.
    expect(cuesFromWords([{ text: "a", start: 1, end: 1.2 }, { text: "b", start: 1.5, end: 1.6 }, { text: "c", start: 1.4, end: 2 }], 30)[0]!.words).toEqual([0, 15, 15]);
    expect(spokenFrom({ ...cue("a", 0, 60, "a\ufeffb cc"), words: [0, 20] }, 30)).toEqual([0, 20]);
    expect(spokenFrom({ ...cue("a", 30, 74, "Welcome back."), words: [0, 10] }, 30)).toEqual([30, 40]);
    // Times for other words than it has say nothing.
    expect(spokenFrom({ ...cue("a", 30, 74, "Welcome back."), words: [0, 10, 20] }, 30)).toEqual([30, 57]);
    expect(spokenFrom(cue("a", 0, 30, ""), 30)).toEqual([]);
  });

  it("goes along with its caption: moved, trimmed at the front, or said otherwise", () => {
    const s = seq([{ ...cue("a", 30, 90, "One two"), words: [0, 30] }]);
    const words = (op: Parameters<typeof applyCaptionOp>[1]) => applyCaptionOp(s, op).captions!.cues[0]!.words;
    expect(words({ type: "cueTime", cueId: "a", start: 60, end: 120 })).toEqual([0, 30]);
    expect(words({ type: "cueTime", cueId: "a", start: 45 })).toEqual([0, 15]);
    expect(words({ type: "cueText", cueId: "a", text: "One too" })).toEqual([0, 30]);
    expect(words({ type: "cueText", cueId: "a", text: "One" })).toBeUndefined();
  });

  it("stays 5% from every edge, and in the middle where it doesn't fit", () => {
    const frame = { width: 1920, height: 1080 };
    expect(placedMiddle({ x: 960, y: 800 }, { width: 600, height: 90 }, 0, frame)).toEqual({ x: 960, y: 800 });
    expect(placedMiddle({ x: 0, y: 5000 }, { width: 600, height: 90 }, 10, frame)).toEqual({ x: 406, y: 971 });
    expect(placedMiddle({ x: 0, y: 0 }, { width: 1728, height: 90 }, 0, frame)).toEqual({ x: 960, y: 99 });
  });

  it("has letters on a colour that can be read", () => {
    expect(["#ffd60a", "#2244cc", "#ffffff", "#000000"].map(onColour)).toEqual(["#111111", "#ffffff", "#111111", "#ffffff"]);
  });
});

describe("captions from recognised words (18, core 3)", () => {
  it("breaks lines at a sentence's end and maps each cue to frames once", () => {
    const cues = cuesFromWords(
      [
        { text: "This", start: 12.01, end: 12.3 },
        { text: "is", start: 12.3, end: 12.5 },
        { text: "our", start: 12.5, end: 12.8 },
        { text: "first", start: 12.8, end: 13.2 },
        { text: "pour.", start: 13.2, end: 15.98 },
        { text: "Let", start: 16.0, end: 16.2 },
        { text: "it", start: 16.2, end: 16.3 },
        { text: "steep.", start: 16.3, end: 17.0 },
      ],
      30,
    );
    expect(cues.map(({ start, end, text, heard }) => ({ start, end, text, heard }))).toEqual([
      { start: 360, end: 479, text: "This is our first pour.", heard: "This is our first pour." },
      { start: 480, end: 510, text: "Let it steep.", heard: "Let it steep." },
    ]);
  });

  it("breaks at a pause and at a long line, and never lets a cue run into the next", () => {
    const words = [
      { text: "one", start: 0, end: 0.5 },
      { text: "two", start: 1.5, end: 2.04 },
      { text: "three", start: 2.02, end: 2.5 },
    ];
    // A second's pause after "one"; "two" ends after "three" starts, so its cue is cut back to the next start.
    const cues = cuesFromWords(words, 30);
    expect(cues.map((c) => [c.text, c.start, c.end])).toEqual([["one", 0, 15], ["two three", 45, 75]]);
    const long = cuesFromWords("a fairly long sentence that keeps going without any stop at all here".split(" ").map((text, i) => ({ text, start: i / 4, end: i / 4 + 0.2 })), 30);
    expect(long.length).toBeGreaterThan(1);
    expect(long.every((c) => c.text.length <= 42)).toBe(true);
  });
});

describe("SRT import (18, core 3)", () => {
  it("keeps cues that touch on an off-frame time touching, at 30, 29.97 and 23.976 fps (review)", () => {
    const srt = "1\n00:00:01,000 --> 00:00:02,510\nA\n\n2\n00:00:02,510 --> 00:00:04,333\nB\n\n3\n00:00:04,333 --> 00:00:05,000\nC\n";
    for (const fps of [30, 30000 / 1001, 24000 / 1001]) {
      const r = parseSrt(srt, fps);
      if (!("cues" in r)) throw new Error(`refused at ${fps}: ${JSON.stringify(r.error)}`);
      const [a, b, c] = r.cues;
      expect(a!.end).toBe(b!.start);
      expect(b!.end).toBe(c!.start);
      expect(b!.start).toBe(Math.floor(2.51 * fps));
    }
    // 30 fps: 2.51 s is frame 75.3, so A ends where B starts (75), not at 76.
    expect((parseSrt(srt, 30) as { cues: Cue[] }).cues.map((c) => [c.start, c.end])).toEqual([[30, 75], [75, 129], [129, 150]]);
    // A real overlap in the file is still refused, even by a millisecond.
    expect(parseSrt("1\n00:00:01,000 --> 00:00:02,511\nA\n\n2\n00:00:02,510 --> 00:00:03,000\nB", 30)).toEqual({ error: { cue: 2, reason: "It overlaps the caption before it." } });
  });

  it("reads times and multiline text, floors starts and rounds ends up to frames", () => {
    const r = parseSrt("\uFEFF1\r\n00:00:04,000 --> 00:00:07,520\r\nWe started\r\nwith a sketch.\r\n\r\n2\r\n00:00:08,000 --> 00:00:10,010\r\nThen we made a sample.\r\n", 30);
    expect("cues" in r && r.cues.map(({ start, end, text }) => ({ start, end, text }))).toEqual([
      { start: 120, end: 226, text: "We started\nwith a sketch." },
      { start: 240, end: 301, text: "Then we made a sample." },
    ]);
  });

  it("refuses the whole file with the first affected cue and why", () => {
    expect(parseSrt("", 30)).toEqual({ error: { cue: 1, reason: "The file has no captions." } });
    expect(parseSrt("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:01,500 --> 00:00:03,000\nB", 30)).toEqual({ error: { cue: 2, reason: "It overlaps the caption before it." } });
    expect(parseSrt("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n1:2 --> 3\nB", 30)).toEqual({ error: { cue: 2, reason: "Its times aren’t in SRT form (00:00:01,000 --> 00:00:02,500)." } });
    expect(parseSrt("1\n00:00:03,000 --> 00:00:02,000\nA", 30)).toEqual({ error: { cue: 1, reason: "It ends before it starts." } });
    expect(parseSrt("1\n00:00:01,000 --> 00:00:02,000\n", 30)).toEqual({ error: { cue: 1, reason: "It has no text." } });
  });
});

describe("caption edits (18, core 5 and 6)", () => {
  const three = () => seq([cue("a", 120, 240), cue("b", 360, 480, "This is our first poor."), cue("c", 480, 600)]);

  it("corrects text only: times and recognition data stay", () => {
    const s = applyCaptionOp(seq([{ ...cue("b", 360, 480, "poor"), heard: "poor" }]), { type: "cueText", cueId: "b", text: "pour" });
    expect(s.captions!.cues[0]).toEqual({ id: "b", start: 360, end: 480, text: "pour", heard: "poor" });
  });

  it("moves one edge at least a frame long, never over a neighbour or on a locked track", () => {
    expect(applyCaptionOp(three(), { type: "cueTime", cueId: "b", end: 465 }).captions!.cues[1]).toMatchObject({ start: 360, end: 465 });
    expect(applyCaptionOp(three(), { type: "cueTime", cueId: "b", end: 481 }).captions!.cues[1]!.end).toBe(480);
    expect(applyCaptionOp(three(), { type: "cueTime", cueId: "b", start: 480 }).captions!.cues[1]!.start).toBe(360);
    expect(applyCaptionOp(three(), { type: "cueTime", cueId: "b", start: 230 }).captions!.cues[1]!.start).toBe(360);
    expect(cueTimeProblem(three().captions!, "b", 360, 360)).toBe("A caption is at least a frame long.");
    expect(cueTimeProblem(three().captions!, "b", 300, 480)).toBeNull();
    expect(cueTimeProblem({ ...three().captions!, locked: true }, "b", 300, 480)).toBe("The captions track is locked.");
  });

  it("deletes a caption as a gap, and finds the cue showing at a frame", () => {
    const s = applyCaptionOp(three(), { type: "removeCue", cueId: "b" });
    expect(s.captions!.cues.map((c) => [c.id, c.start, c.end])).toEqual([["a", 120, 240], ["c", 480, 600]]);
    expect(cueAt(three(), 479)?.id).toBe("b");
    expect(cueAt(three(), 480)?.id).toBe("c");
    expect(cueAt(s, 400)).toBeUndefined();
  });

  it("styles all captions or one, and resets each scope on its own", () => {
    let s = applyCaptionOp(three(), { type: "captionStyle", patch: { size: 64 } });
    s = applyCaptionOp(s, { type: "captionStyle", cueId: "b", patch: { position: "top", background: "box" } });
    const track = s.captions!;
    expect(styleOf(track, track.cues[1])).toEqual({ ...DEFAULT_CAPTION_STYLE, size: 64, position: "top", background: "box" });
    expect(styleOf(track, track.cues[0])).toEqual({ ...DEFAULT_CAPTION_STYLE, size: 64 });
    const cueReset = applyCaptionOp(s, { type: "captionStyle", cueId: "b", patch: null }).captions!;
    expect(cueReset.cues[1]!.style).toBeUndefined();
    expect(cueReset.style.size).toBe(64);
    const allReset = applyCaptionOp(s, { type: "captionStyle", patch: null }).captions!;
    expect(allReset.style).toEqual(DEFAULT_CAPTION_STYLE);
    expect(allReset.cues[1]!.style).toEqual({ position: "top", background: "box" });
  });

  it("changes nothing on a locked track, and replaces or removes the track whole through applyEdit", () => {
    const locked = seq([cue("a", 0, 30)], true);
    expect(applyCaptionOp(locked, { type: "cueText", cueId: "a", text: "x" })).toBe(locked);
    expect(applyCaptionOp(locked, { type: "removeCue", cueId: "a" })).toBe(locked);
    const replaced = applyEdit(three(), { type: "setCaptions", captions: captionTrack([cue("z", 0, 30)]) }, () => 0);
    expect(replaced.captions!.cues.map((c) => c.id)).toEqual(["z"]);
    expect(applyEdit(three(), { type: "setCaptions", captions: null }, () => 0).captions).toBeUndefined();
  });
});

describe("a locked captions track (review)", () => {
  it("is never replaced or removed", () => {
    const seq = { fps: 30, tracks: [], clips: [], captions: { ...captionTrack([{ id: "k", start: 0, end: 30, text: "Kept" }]), locked: true } } as unknown as Sequence;
    expect(applyCaptionOp(seq, { type: "setCaptions", captions: captionTrack([{ id: "n", start: 0, end: 30, text: "New" }]) })).toBe(seq);
    expect(applyCaptionOp(seq, { type: "setCaptions", captions: null })).toBe(seq);
  });
});
