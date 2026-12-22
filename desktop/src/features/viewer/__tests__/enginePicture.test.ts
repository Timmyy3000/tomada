import { describe, expect, it, vi } from "vitest";
import type { EnginePicture } from "../../../adapter/engine/engineClient";
import { picturesAt } from "../playback";
import { planOf } from "../picturePlan";
import { PictureQueue } from "../pictureQueue";
import { stretchesOf, withPrepared } from "../useEnginePicture";
import type { Sequence } from "../../../domain/types";

const FPS = { n: 30n, d: 1n };
const clip = (id: string, start: string, duration: string, more: object = {}) => ({ id, media: "m", stream: "video", track: 0, start, source_in: "0", duration, ...more });
const state = (over: { clips?: object[]; layers?: object[]; timeline?: object; more?: object } = {}) => ({
  name: "Film",
  background: null,
  canvas: { width: 1920, height: 1080 },
  layers: over.layers ?? [],
  timeline: { frame_rate: "30", audio_rate: 48000, audio_tracks: [], clips: over.clips ?? [clip("a", "0", "5"), clip("b", "5", "5")], ...over.timeline },
  ...over.more,
});
const plan = (over?: Parameters<typeof state>[0]) => planOf(state(over), FPS);
const title = (over: object = {}) => ({ id: "t1", kind: "text", text: "Hi", motion: { start: "4", duration: "1" }, ...over });

describe("what only the engine can draw", () => {
  const always = (p: ReturnType<typeof plan>) => p.engineOnly(0, 1) && p.engineOnly(299, 300);

  it("leaves clips, placement, blur, keys, dissolves, captions and sound to the viewer", () => {
    const p = plan({
      clips: [
        clip("a", "0", "5", { framing: "fit", transform: { x: 4, scale: 0.5 }, effects: [{ id: "e", effect: "blur", radius: 4 }] }),
        clip("b", "5", "5", { keyframes: [{ property: "scale", keys: [{ at: "0", value: 1, ease: "smooth" }] }] }),
        { ...clip("s", "0", "10"), stream: "audio", brand_new_sound_thing: 1 },
      ],
      timeline: { master_gain_db: -3, transitions: [{ id: "x", transition: "dissolve", from: "a", to: "b", before: "1/5", after: "1/5" }], captions: { cues: [{ start: "0", end: "1", text: "Hi" }] } },
    });
    expect(p.engineOnly(0, 300)).toBe(false);
  });

  it("takes a layer for just the frames it is on screen", () => {
    const p = plan({ layers: [title()] });
    expect([p.engineOnly(0, 120), p.engineOnly(120, 121), p.engineOnly(149, 150), p.engineOnly(150, 300)]).toEqual([false, true, true, false]);
  });

  it("reads a layer's own time: with a duration, to the end without one, and always with neither", () => {
    const at = (time: object) => [0, 60, 120, 299].map((f) => plan({ layers: [{ id: "t", kind: "vector", ...time }] }).engineOnly(f, f + 1));
    expect(at({ start: "2", duration: "2" })).toEqual([false, true, false, false]);
    expect(at({ start: "2" })).toEqual([false, true, true, true]);
    expect(at({ duration: "2", motion: { trim: {} } })).toEqual([true, false, false, false]);
    expect(at({ motion: { trim: {} } })).toEqual([true, true, true, true]);
  });

  it("draws the back, spring and curve easings itself", () => {
    const keyed = (ease: unknown) => plan({ clips: [clip("a", "0", "10", { keyframes: [{ property: "scale", keys: [{ at: "0", value: 1, ease }] }] })] }).engineOnly(0, 1);
    expect(["back", "spring", { cubic_bezier: [0, 0, 1, 1] }, "bounce"].map(keyed)).toEqual([false, false, false, true]);
  });

  it("takes anything it has never heard of", () => {
    expect(plan({ clips: [clip("a", "0", "5", { mask: { shape: "oval" } }), clip("b", "5", "5")] }).engineOnly(0, 1)).toBe(true);
    expect(plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5", { effects: [{ id: "e", effect: "glow" }] })] }).engineOnly(0, 150)).toBe(false);
    expect(plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5", { effects: [{ id: "e", effect: "glow" }] })] }).engineOnly(150, 151)).toBe(true);
    expect(plan({ clips: [clip("a", "0", "10", { keyframes: [{ property: "scale", keys: [{ at: "0", value: 1, ease: { out: 4 } }] }] })] }).engineOnly(0, 1)).toBe(true);
    expect(always(plan({ timeline: { grade: { look: "warm" } } }))).toBe(true);
    expect(always(plan({ more: { background: "#ff0000" } }))).toBe(true);
    expect(always(plan({ layers: [{ id: "t", kind: "hologram" }] }))).toBe(true);
    const wipe = plan({ clips: [clip("a", "0", "2"), clip("b", "2", "2"), clip("c", "4", "6")], timeline: { transitions: [{ id: "x", transition: "wipe", from: "a", to: "b", before: "1/5", after: "1/5" }] } });
    expect([wipe.engineOnly(0, 120), wipe.engineOnly(120, 300)]).toEqual([true, false]);
  });

  it("takes a clip whose file this computer can't play, and only it", () => {
    const p = planOf(state({ clips: [clip("a", "0", "5"), clip("b", "5", "5", { media: "lossless" })] }), FPS, (m) => m !== "lossless");
    expect([p.engineOnly(0, 150), p.engineOnly(150, 151)]).toEqual([false, true]);
  });

  it("takes more pictures at once than the viewer decodes", () => {
    const stack = (n: number) => plan({ clips: Array.from({ length: n }, (_, i) => ({ ...clip(`c${i}`, "1", "1"), track: i })) });
    expect(stack(3).engineOnly(0, 300)).toBe(false);
    expect([stack(4).engineOnly(30, 60), stack(4).engineOnly(60, 300)]).toEqual([true, false]);
  });
});

describe("what an edit changed", () => {
  const changed = (a: Parameters<typeof state>[0], b: Parameters<typeof state>[0]) => [0, 60, 120, 180, 240].filter((f) => plan(a).key(f, f + 60) !== plan(b).key(f, f + 60));

  it("is only the stretches where the edited thing shows, before or after", () => {
    expect(changed({ layers: [title()] }, { layers: [title({ text: "Hello" })] })).toEqual([120]);
    expect(changed({ layers: [title()] }, { layers: [title({ motion: { start: "9", duration: "1" } })] })).toEqual([120, 240]);
    expect(changed({}, { clips: [clip("a", "0", "5"), clip("b", "5", "5", { source_in: "1" })] })).toEqual([120, 180, 240]);
  });

  it("is nothing for sound, names or a target length, and everything for the canvas", () => {
    expect(changed({}, { clips: [clip("a", "0", "5"), clip("b", "5", "5"), { ...clip("s", "0", "9"), stream: "audio" }], timeline: { master_gain_db: 3, target_duration: "60" }, more: { name: "New" } })).toEqual([]);
    expect(changed({}, { more: { canvas: { width: 10, height: 10 } } })).toHaveLength(5);
  });

  it("follows a reference: a mask that shows elsewhere changes what it masks", () => {
    const masked = title({ mask: { layer: "shape" } });
    const shape = (svg: string) => ({ id: "shape", kind: "vector", svg, motion: { start: "0", duration: "1" } });
    expect(changed({ layers: [shape("one"), masked] }, { layers: [shape("two"), masked] })).toEqual([0, 120]);
  });

  it("sees layers change places", () => {
    const other = title({ id: "t2", text: "Over" });
    expect(changed({ layers: [title(), other] }, { layers: [other, title()] })).toEqual([120]);
  });
});

describe("prepared stretches", () => {
  it("lie on a fixed grid, only where they're needed, and cover the viewer's own pictures", () => {
    const stretches = stretchesOf(plan({ layers: [title()] }), 290, 30);
    expect(stretches.map((s) => [s.from, s.to])).toEqual([[120, 180]]);
    const track = { id: "V1", ref: "V1", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null } as const;
    const seq = { fps: 30, frame: { width: 1920, height: 1080 }, tracks: [track], clips: [{ id: "a", trackId: "V1", assetId: "m", start: 0, sourceIn: 0, duration: 300 }] } as unknown as Sequence;
    const media = [{ id: "m", name: "m", kind: "video", duration: 300, width: 1920, height: 1080, hasAudio: false, status: "ready", addedAt: 0 }] as const;
    const shown = withPrepared(seq, [...media], stretches, new Map([[stretches[0]!.key, "asset://part"]]));
    expect(picturesAt(shown.seq, shown.media, 119).map((l) => l.clip.id)).toEqual(["a"]);
    expect(picturesAt(shown.seq, shown.media, 135).map((l) => [l.asset.url, l.time])).toEqual([["asset://part", 0.5]]);
    expect(withPrepared(seq, [...media], stretches, new Map()).seq).toBe(seq);
  });
});

describe("the preview engine's queue", () => {
  const S = (from: number) => ({ from, to: from + 60, key: `s${from}` });
  function engine() {
    const jobs: { what: string; signal: AbortSignal; done: (url: string) => void; fail: (e: Error) => void }[] = [];
    const job = (what: string, signal: AbortSignal) =>
      new Promise<string>((done, fail) => {
        jobs.push({ what, signal, done, fail });
        signal.addEventListener("abort", () => fail(new Error("cancelled")));
      });
    const e: EnginePicture = { state: {}, fps: FPS, frame: (f, _file, s) => job(`frame ${f}`, s), stretch: (a, b, _file, s) => job(`${a}-${b}`, s) };
    return { e, jobs };
  }
  const settle = () => new Promise((r) => setTimeout(r));

  it("draws the paused frame first, then stretches from the playhead on, then the ones before it", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    q.set({ engine: e, still: { frame: 70, key: "f70" }, stretches: [S(0), S(60), S(120)], playhead: 70 });
    for (let i = 0; i < 4; i++) {
      await settle();
      jobs[i]!.done(`url${i}`);
    }
    await settle();
    expect(jobs.map((j) => j.what)).toEqual(["frame 70", "60-120", "120-180", "0-60"]);
    expect(q.stills.get("f70")).toBe("url0?f70");
    expect([...q.ready]).toEqual([["s60", "url1"], ["s120", "url2"], ["s0", "url3"]]);
  });

  it("stops a stretch for a new frame, takes it up again after, and draws only the latest frame of a scrub", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    const at = (frame: number | null) => q.set({ engine: e, still: frame === null ? null : { frame, key: `f${frame}` }, stretches: [S(0)], playhead: frame ?? 0 });
    at(null);
    at(1);
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    at(2);
    at(3);
    jobs[1]!.done("one");
    await settle();
    jobs[2]!.done("three");
    await settle();
    expect(jobs.map((j) => j.what)).toEqual(["0-60", "frame 1", "frame 3", "0-60"]);
    expect(q.failed.size).toBe(0);
  });

  it("stops a stretch an edit changed, and doesn't try a failed one again until something changes", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    q.set({ engine: e, still: null, stretches: [S(0)], playhead: 0 });
    q.set({ engine: { ...e }, still: null, stretches: [{ ...S(0), key: "edited" }], playhead: 0 });
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    jobs[1]!.fail(new Error("gpu_memory"));
    await settle();
    expect(jobs).toHaveLength(2);
    expect(q.failed.get("edited")).toBe("gpu_memory");
    q.retry();
    expect(jobs).toHaveLength(3);
  });
});
