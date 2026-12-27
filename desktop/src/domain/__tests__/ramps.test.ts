import { describe, expect, it } from "vitest";
import { continues, isCut, sameMapping, shownOf } from "../../features/viewer/playback";
import { workOf } from "../agentWork";
import { audioStamp } from "../captions";
import { applyEdit } from "../edits";
import { heardByEngine, mixAt } from "../mix";
import { asFilmed, backwards, holds, pace, percent, played, room, sourceAt, sourceSpan, speedProblem, speeds, speedWords, varies, VARIES } from "../speed";
import type { Clip, MediaAsset, Ramp, Sequence, Track } from "../types";

const clip = (more: Partial<Clip> = {}): Clip => ({ id: "v", trackId: "V1", assetId: "m", start: 0, sourceIn: 0, duration: 33 / 4, ...more });
/** One frame a second, so that frames are seconds: slow from 3 s on, as filmed again from 6 s on. */
const RAMPS: Ramp[] = [
  { at: 3, duration: 1, to: 1 / 4, from: 3 },
  { at: 6, duration: 1, to: 1, from: 33 / 8 },
];
const ramped = clip({ ramps: RAMPS });
/** The engine gives whole ticks of 1/705600000 s inside a ramp: the exact place is half of one away at the most. */
const TICK = 1 / 705_600_000;

/** At 30 frames a second, on whole frames: 20 s of the film from 1 s of the file on. */
const at30: Clip = clip({ start: 60, sourceIn: 30, duration: 300, ramps: [{ at: 90, duration: 30, to: 0.25, from: 120 }, { at: 180, duration: 30, to: 1, from: 153.75 }] });
const track = (id: string) => ({ id, ref: id, role: id.startsWith("V") ? "video" : "audio" }) as Track;
const film = (...clips: Clip[]) => ({ fps: 30, frame: { width: 1920, height: 1080 }, tracks: ["V1", "A1"].map(track), clips }) as unknown as Sequence;
const edited = (op: Parameters<typeof applyEdit>[1], ...clips: Clip[]) => applyEdit(film(...clips), op, () => 600).clips;

describe("a clip that changes its speed on the way", () => {
  it("is where the engine has it, before, inside, between and after its ramps", () => {
    const table: [number, number][] = [
      [3 / 2, 3 / 2], [3, 3], [31 / 10, 247943 / 80000], [7 / 2, 439 / 128], [39 / 10, 287943 / 80000], [4, 29 / 8], [5, 31 / 8], [6, 33 / 8],
      [25 / 4, 740483789 / 176400000], [13 / 2, 553 / 128], [7, 19 / 4], [8, 23 / 4], [33 / 4, 6],
    ];
    for (const [t, source] of table) expect(Math.abs(sourceAt(ramped, t) - source), `at ${t} s`).toBeLessThanOrEqual(TICK / 2 + 1e-12);
    // Its own start says nothing where there are ramps.
    expect(sourceAt({ ...ramped, sourceIn: 99 }, 5)).toBe(31 / 8);
    expect(sourceSpan(ramped)).toEqual([0, 6]);
    expect([played(ramped), pace(ramped)]).toEqual([6, 6 / (33 / 4)]);
    expect([holds(ramped), backwards(ramped), asFilmed(ramped), varies(ramped)]).toEqual([false, false, false, true]);
  });

  it("goes on in two parts just as it did in one, wherever it is cut", () => {
    for (let at = 61; at < 360; at++) {
      const [a, b] = edited({ type: "split", clipIds: ["v"], at }, at30) as [Clip, Clip];
      expect([a.duration, b.start, b.duration]).toEqual([at - 60, at, 360 - at]);
      expect(b.ramps!.map((r) => r.at)).toEqual([90 - (at - 60), 180 - (at - 60)]);
      for (const into of [0, 1, 7, b.duration]) expect(sourceAt(b, into)).toBeCloseTo(sourceAt(at30, at - 60 + into), 9);
      expect(b.sourceIn).toBeCloseTo(sourceAt(b, 0), 9);
      expect(continues(shownOf({ asset: { id: "m" }, clip: a }), shownOf({ asset: { id: "m" }, clip: b }))).toBe(true);
    }
  });

  it("is trimmed on the same places, inside a ramp too, and as far as its file goes", () => {
    const [start] = edited({ type: "trim", clipId: "v", edge: "start", delta: 100 }, at30) as [Clip];
    expect([start.start, start.duration, start.ramps![0]!.at]).toEqual([160, 200, -10]);
    for (const into of [0, 5, 50, 200]) expect(sourceAt(start, into)).toBeCloseTo(sourceAt(at30, 100 + into), 9);
    // 30 frames of the file lie before it, and behind it what it has not played of 600: whole frames of it.
    expect(room(at30, 600)).toEqual({ start: 30, end: Math.floor(600 - sourceAt(at30, 300)) });
    // Back out from inside the slow part: through the ramp to the file's first frame.
    const [late] = edited({ type: "trim", clipId: "v", edge: "start", delta: 150 }, at30) as [Clip];
    expect(room(late, 600)).toEqual({ start: 180, end: Math.floor(600 - sourceAt(at30, 300)) });
    // Its file ends inside the second ramp.
    const [short] = edited({ type: "trim", clipId: "v", edge: "end", delta: -150 }, at30) as [Clip];
    const { end } = room(short, 160);
    expect(sourceAt(short, short.duration + end)).toBeLessThanOrEqual(160);
    expect(sourceAt(short, short.duration + end + 1)).toBeGreaterThan(160);
    expect(edited({ type: "trim", clipId: "v", edge: "start", delta: -500 }, at30)[0]).toMatchObject({ start: 30, duration: 330 });
  });

  it("says between which speeds it goes, and one speed where a part goes evenly", () => {
    expect([speeds(at30), speedWords(at30)]).toEqual([[0.25, 1], "25% to 100%"]);
    const part = (from: number, to: number) => {
      const [whole] = edited({ type: "trim", clipId: "v", edge: "start", delta: from }, at30) as [Clip];
      return edited({ type: "trim", clipId: "v", edge: "end", delta: to - 300 }, whole)[0]!;
    };
    // Before every ramp, between them, inside one, and after them all.
    expect([part(0, 90), part(120, 180), part(95, 110), part(210, 300)].map((c) => [speeds(c), speedWords(c), varies(c)])).toEqual([
      [[1, 1], null, false],
      [[0.25, 0.25], "25%", false],
      [[0.25, 1], "25% to 100%", true],
      [[1, 1], null, false],
    ]);
    expect(percent(part(120, 180))).toBe(25);
    expect(speedWords({ ...at30, speed: 1.5, ramps: [{ at: 90, duration: 30, to: 1 / 3, from: 165 }] })).toBe("33.3% to 150%");
  });

  it("gets no one speed by hand, but a part that goes evenly does", () => {
    const op = { type: "speed" as const, clipId: "v", duration: 100, backwards: false, push: true };
    expect(speedProblem(film(at30), op)).toBe(VARIES);
    expect(edited(op, at30)).toEqual([at30]);
    // Its sound varies too: said of either.
    expect(speedProblem(film({ ...at30, ramps: undefined as never, linkId: "l" }, { ...at30, id: "s", trackId: "A1", linkId: "l" }), op)).toBe(VARIES);
    const [slow] = edited({ type: "trim", clipId: "v", edge: "end", delta: -120 }, edited({ type: "trim", clipId: "v", edge: "start", delta: 120 }, at30)[0]!) as [Clip];
    expect(speedProblem(film(slow), { ...op, duration: 15 })).toBeNull();
    const [even] = edited({ ...op, duration: 15 }, slow) as [Clip];
    expect(even).toEqual({ id: "v", trackId: "V1", assetId: "m", start: 180, sourceIn: 138.75, duration: 15 });
  });

  it("holds a frame of it at its place, which stands still", () => {
    const clips = edited({ type: "hold", clipId: "v", at: 165, duration: 30 }, at30).sort((a, b) => a.start - b.start);
    expect(clips.map((c) => [c.start, c.duration, holds(c), !!c.ramps])).toEqual([[60, 105, false, true], [165, 30, true, false], [195, 195, false, true]]);
    expect(clips[1]!.sourceIn).toBeCloseTo(sourceAt(at30, 105), 9);
  });

  it("is heard from the engine only, and counts as another sound once its ramps change", () => {
    const sound = { ...at30, id: "s", trackId: "A1" };
    const media = [{ id: "m", kind: "audio", hasAudio: true, duration: 600 }] as unknown as MediaAsset[];
    expect(heardByEngine(film(sound), 70)).toBe(true);
    expect(mixAt(film(sound), media, 70).voices).toEqual([]);
    const { ramps: _r, ...plain } = sound;
    expect(mixAt(film(plain), media, 70).voices).toHaveLength(1);
    const stamps = [plain, sound, { ...sound, ramps: [sound.ramps![0]!] }].map((c) => audioStamp(film(c), "A1"));
    expect(new Set(stamps).size).toBe(3);
  });

  it("is another picture once its ramps change, and none that a plain sound could follow", () => {
    const of = (c: Clip) => shownOf({ asset: { id: "m" }, clip: c })!;
    expect(isCut(of(at30), of(structuredClone(at30)))).toBe(false);
    expect(isCut(of(at30), of({ ...at30, ramps: [{ ...at30.ramps![0]!, to: 0.5 }, at30.ramps![1]!] }))).toBe(true);
    const { ramps: _r, ...plain } = at30;
    expect([sameMapping(of(at30), of(plain)), sameMapping(of(plain), of(plain))]).toEqual([false, true]);
  });

  it("is told as faster or slower when an agent changes it, and as cut or trimmed when that is all", () => {
    const media = [{ id: "m", name: "run.mp4" }] as unknown as MediaAsset[];
    const says = (from: Clip[], to: Clip[]) => workOf(film(...from), film(...structuredClone(to)), media)?.says;
    const { ramps: _r, ...plain } = at30;
    expect(says([plain], [at30])).toBe("changed how fast “run.mp4” goes");
    expect(says([at30], [{ ...at30, ramps: [at30.ramps![0]!] }])).toBe("changed how fast “run.mp4” goes");
    expect(says([at30], edited({ type: "trim", clipId: "v", edge: "start", delta: 100 }, at30))).toMatch(/^made “run\.mp4” 3\.3 s shorter/);
    // Inside a ramp, where places are worked out.
    for (const at of [157, 163, 171]) expect(says([at30], edited({ type: "split", clipIds: ["v"], at }, at30))).toMatch(/^cut “run\.mp4”/);
    // A frame held in one has no ramps itself, and the engine's place for it is a digit off the app's, to either side.
    const cut = says([plain], edited({ type: "hold", clipId: "v", at: 158, duration: 30 }, plain));
    expect(cut).toMatch(/^cut “run\.mp4” in two/);
    for (const off of [-2e-8, 2e-8]) {
      const held = edited({ type: "hold", clipId: "v", at: 158, duration: 30 }, at30).map((c) => (holds(c) ? { ...c, sourceIn: c.sourceIn + off } : c));
      expect(says([at30], held)).toBe(cut);
      // Ramped and held in one go: only what is left of the clip has ramps.
      expect(says([plain], held)).toBe(cut);
    }
  });
});
