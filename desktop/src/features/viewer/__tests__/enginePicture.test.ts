import { describe, expect, it, vi } from "vitest";
import type { EnginePicture } from "../../../adapter/engine/engineClient";
import { continues, picturesAt } from "../playback";
import { planOf } from "../picturePlan";
import { NO_ROOM, PictureQueue, type PictureWork } from "../pictureQueue";
import { stretchesOf, withPrepared } from "../useEnginePicture";
import type { Sequence } from "../../../domain/types";

const FPS = { n: 30n, d: 1n };
const clip = (id: string, start: string, duration: string, more: object = {}) => ({ id, media: "m", stream: "video", track: 0, start, source_in: "0", duration, ...more });
const state = (over: { clips?: object[]; layers?: object[]; groups?: object[]; timeline?: object; more?: object } = {}) => ({
  name: "Film",
  background: null,
  canvas: { width: 1920, height: 1080 },
  layers: over.layers ?? [],
  ...(over.groups ? { layer_groups: over.groups } : {}),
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

  it("leaves images to the viewer, but a dissolve with one that is transparent to the engine", () => {
    const clips = [clip("a", "0", "5"), clip("b", "5", "5", { media: "logo", still: true, framing: "fit" })];
    const timeline = { transitions: [{ id: "x", transition: "dissolve", from: "a", to: "b", before: "1", after: "1" }] };
    const of = (clear: string[]) => planOf(state({ clips, timeline }), FPS, () => true, (m) => clear.includes(m));
    expect(of([]).engineOnly(0, 300)).toBe(false);
    const p = of(["logo"]);
    expect([p.engineOnly(0, 120), p.engineOnly(120, 180), p.engineOnly(180, 300)]).toEqual([false, true, false]);
  });

  it("names another picture when a part of the film is hidden, and none for being in one", () => {
    const clips = [clip("a", "0", "5"), clip("b", "5", "5", { group: "fight" })];
    const timeline = { captions: { cues: [{ id: "c", start: "6", end: "7", text: "Hi", group: "fight" }] } };
    const free = plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5")], timeline: { captions: { cues: [{ id: "c", start: "6", end: "7", text: "Hi" }] } } });
    const shown = plan({ clips, timeline });
    const hidden = plan({ clips, timeline, more: { layer_groups: [{ group: "fight", hidden: true }] } });
    expect([shown.engineOnly(0, 300), hidden.engineOnly(0, 300)]).toEqual([false, false]);
    expect(shown.key(180, 210)).toBe(free.key(180, 210));
    expect(hidden.key(180, 210)).not.toBe(shown.key(180, 210));
    expect(hidden.key(0, 60)).toBe(shown.key(0, 60));
  });

  it("leaves a clip at another speed to the engine, and takes no piece at another speed for its going on", () => {
    const p = plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5", { speed: "2" })] });
    expect([p.engineOnly(0, 150), p.engineOnly(150, 300)]).toEqual([false, true]);
    const piece = { assetId: "m", start: 0, sourceIn: 0, duration: 30 };
    expect(continues({ ...piece, speed: 2 }, { ...piece, start: 30, sourceIn: 60, speed: 2 })).toBe(true);
    expect(continues({ ...piece, speed: 2 }, { ...piece, start: 30, sourceIn: 30 })).toBe(false);
    expect(continues(piece, { ...piece, start: 30, sourceIn: 30 })).toBe(true);
  });

  it("leaves a video drawn with its transparency to the engine, and another clip of the same file to the viewer", () => {
    const p = plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5", { clear: true })] });
    expect([p.engineOnly(0, 150), p.engineOnly(150, 300)]).toEqual([false, true]);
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

  it("draws the back, spring, curve and held easings itself", () => {
    const keyed = (ease: unknown) => plan({ clips: [clip("a", "0", "10", { keyframes: [{ property: "scale", keys: [{ at: "0", value: 1, ease }] }] })] }).engineOnly(0, 1);
    expect(["back", "spring", { cubic_bezier: [0, 0, 1, 1] }, "hold", "jump", "bounce"].map(keyed)).toEqual([false, false, false, false, false, true]);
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

  it("takes a dissolve when either of its clips is the engine's, for just its span", () => {
    const dissolve = (a: object, b: object) => plan({ clips: [clip("a", "0", "4", a), clip("b", "4", "4", b), clip("c", "8", "2")], timeline: { transitions: [{ id: "x", transition: "dissolve", from: "a", to: "b", before: "1", after: "1/2" }] } });
    const at = (p: ReturnType<typeof plan>) => [89, 90, 119, 120, 134, 135, 239].map((f) => p.engineOnly(f, f + 1));
    expect(at(dissolve({}, {}))).toEqual([false, false, false, false, false, false, false]);
    expect(at(dissolve({}, { mask: 1 }))).toEqual([false, true, true, true, true, true, true]); // its lead-in shows under a
    expect(at(dissolve({ mask: 1 }, {}))).toEqual([true, true, true, true, true, false, false]); // its lead-out shows under b
  });

  it("goes on playing the footage itself when a track or a layer is locked or hidden", () => {
    const tracks = (...video_tracks: object[]) => plan({ timeline: { video_tracks } });
    const plain = plan();
    for (const p of [tracks({ track: 0, locked: true }), tracks({ track: 1, hidden: true }), tracks({ track: 0, locked: true, hidden: false })]) {
      expect(p.engineOnly(0, 300)).toBe(false);
      expect(p.key(0, 60)).toBe(plain.key(0, 60));
    }
    // What is hidden is in no picture, whatever it would take to draw it, nor is a dissolve of it.
    const masked = { ...clip("m", "1", "1", { mask: { shape: "oval" } }), track: 1 };
    const over = plan({ clips: [clip("a", "0", "5"), clip("b", "5", "5"), masked], timeline: { video_tracks: [{ track: 1, hidden: true }], transitions: [{ id: "x", transition: "wipe", from: "m", to: "m" }] } });
    expect(over.engineOnly(0, 300)).toBe(false);
    expect(over.key(0, 60)).toBe(plain.key(0, 60));
    expect(tracks({ track: 0, hidden: true }).key(0, 60)).not.toBe(plain.key(0, 60));
    expect(plan({ layers: [title({ hidden: true })] }).engineOnly(120, 150)).toBe(false);
    expect(plan({ layers: [title({ hidden: true })] }).key(120, 180)).toBe(plain.key(120, 180));
    expect(plan({ layers: [title({ locked: true })] }).key(120, 180)).toBe(plan({ layers: [title()] }).key(120, 180));
    // Hidden, it still counts for what is cut out by it.
    const cut = (text: string) => plan({ layers: [title({ mask: { layer: "shape" } }), { id: "shape", kind: "text", text, hidden: true, motion: { start: "4", duration: "1" } }] });
    expect(cut("one").key(120, 180)).not.toBe(cut("two").key(120, 180));
    // Something new said of a track may change every picture.
    expect(tracks({ track: 0, blend: "add" }).engineOnly(0, 1)).toBe(true);
  });

  it("takes more pictures at once than the viewer decodes", () => {
    const stack = (n: number) => plan({ clips: Array.from({ length: n }, (_, i) => ({ ...clip(`c${i}`, "1", "1"), track: i })) });
    expect(stack(3).engineOnly(0, 300)).toBe(false);
    expect([stack(4).engineOnly(30, 60), stack(4).engineOnly(60, 300)]).toEqual([true, false]);
  });
});

describe("what an edit changed", () => {
  const changed = (a: Parameters<typeof state>[0], b: Parameters<typeof state>[0]) => [0, 60, 120, 180, 240].filter((f) => plan(a).key(f, f + 60) !== plan(b).key(f, f + 60));

  it("leaves the clips of a group that moves, fades or has an effect to the engine (0.54.0)", () => {
    const clips = [clip("a", "0", "5"), clip("b", "5", "5", { group: "part/shot" })];
    const of = (...groups: object[]) => plan({ clips, groups });
    const keys = (value: number) => ({ group: "part", keyframes: [{ property: "opacity", keys: [{ at: "0", value }] }] });
    for (const set of [keys(0.5), { group: "part/shot", effects: [{ id: "fx", effect: "blur", radius: 4 }] }, { group: "part", shutter: 180 }]) {
      expect([of(set).engineOnly(0, 150), of(set).engineOnly(150, 300)]).toEqual([false, true]);
    }
    expect(of(keys(0.5)).key(160, 170)).not.toBe(of(keys(0.6)).key(160, 170));
    // Another group, or one that only has a name and a lock, changes nothing.
    expect(of({ ...keys(0.5), group: "other" }, { group: "part", locked: true }).engineOnly(0, 300)).toBe(false);
  });

  it("leaves a caption that fades with its group to the engine, also over a clip of no group", () => {
    const timeline = { captions: { cues: [{ id: "q", start: "1", end: "2", text: "Hi", group: "said" }] } };
    const of = (property: string, value: number) => plan({ clips: [clip("a", "0", "5")], timeline, groups: [{ group: "said", keyframes: [{ property, keys: [{ at: "1", value }] }] }] });
    expect([of("opacity", 0.5).engineOnly(0, 30), of("opacity", 0.5).engineOnly(30, 60), of("opacity", 0.5).engineOnly(60, 150)]).toEqual([false, true, false]);
    // Another fade is another picture, there and nowhere else.
    expect(of("opacity", 0.5).key(30, 60)).not.toBe(of("opacity", 0.6).key(30, 60));
    expect(of("opacity", 0.5).key(60, 90)).toBe(of("opacity", 0.6).key(60, 90));
    // A caption isn't moved by its group.
    expect(of("scale", 2).engineOnly(0, 150)).toBe(false);
  });

  it("counts what is set on a group for the layers in it, and only for those", () => {
    const layers = [title({ group: "page/card" })];
    const keys = (value: number) => [{ group: "page", keyframes: [{ property: "scale", keys: [{ at: "4", value }] }] }];
    // Only where the group's layers are is the engine needed, and only there does another key change anything.
    expect(plan({ layers, groups: keys(2) }).engineOnly(0, 1)).toBe(false);
    expect(plan({ layers, groups: keys(2) }).engineOnly(120, 150)).toBe(true);
    expect(changed({ layers, groups: keys(2) }, { layers, groups: keys(3) })).toEqual(changed({ layers }, { layers: [title({ text: "Hello" })] }));
    // Another group's, a lock and a name change no picture; a hidden group's layers leave it.
    expect(changed({ layers }, { layers, groups: [{ group: "other", keyframes: [{ property: "scale", keys: [{ at: "4", value: 2 }] }] }] })).toEqual([]);
    expect(changed({ layers }, { layers, groups: [{ group: "page", locked: true }] })).toEqual([]);
    expect(changed({ layers }, { layers: [title({ group: "sheet" })] })).toEqual([]);
    expect(plan({ layers, groups: [{ group: "page", hidden: true }] }).engineOnly(120, 150)).toBe(false);
  });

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
    expect(stretches.map((s) => [s.from, s.to])).toEqual([[120, 135], [135, 150]]);
    const track = { id: "V1", ref: "V1", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null } as const;
    const seq = { fps: 30, frame: { width: 1920, height: 1080 }, tracks: [track], clips: [{ id: "a", trackId: "V1", assetId: "m", start: 0, sourceIn: 0, duration: 300 }] } as unknown as Sequence;
    const media = [{ id: "m", name: "m", kind: "video", duration: 300, width: 1920, height: 1080, hasAudio: false, status: "ready", addedAt: 0 }] as const;
    const shown = withPrepared(seq, [...media], stretches, new Map([[stretches[1]!.key, "asset://part"]]));
    expect(picturesAt(shown.seq, shown.media, 119).map((l) => l.clip.id)).toEqual(["a"]);
    expect(picturesAt(shown.seq, shown.media, 141).map((l) => [l.asset.url, l.time])).toEqual([["asset://part", 0.2]]);
    expect(withPrepared(seq, [...media], stretches, new Map()).seq).toBe(seq);
  });
});

describe("the preview engine's queue", () => {
  const S = (from: number) => ({ from, to: from + 60, key: `s${from}` });
  const settle = () => new Promise((r) => setTimeout(r));
  /** An engine whose jobs the test ends by hand; `room` answers from `rooms`, else that it fits. */
  function engine(onDisk: string[] = []) {
    const jobs: { what: string; name: string; signal: AbortSignal; done: (url: string) => void; fail: (e: Error) => void }[] = [];
    const rooms: { removed: string[]; fits: boolean }[] = [];
    const asked: string[][] = [];
    const pruned: string[][] = [];
    const job = (what: string, name: string, signal: AbortSignal) =>
      new Promise<string>((done, fail) => {
        jobs.push({ what, name, signal, done, fail });
        signal.addEventListener("abort", () => fail(new Error("cancelled")));
      });
    const e: EnginePicture = {
      state: {},
      fps: FPS,
      frame: (f, name, s) => job(`frame ${f}`, name, s),
      stretch: (a, b, key, s) => job(`${a}-${b}`, key, s),
      drawn: async (keys) => new Map(keys.filter((k) => onDisk.includes(k)).map((k) => [k, `disk:${k}`])),
      room: async (_plan, last) => (asked.push([...last]), rooms.shift() ?? { removed: [], fits: true }),
      prune: async (plan) => void pruned.push([...plan]),
    };
    return { e, jobs, rooms, asked, pruned };
  }
  const work = (e: EnginePicture, over: Partial<PictureWork> = {}): PictureWork => ({ engine: e, still: null, stretches: [], playhead: 0, ahead: 120, idle: false, resting: false, ...over });
  /** Ends each job as it comes, until none does. */
  const finish = async (jobs: ReturnType<typeof engine>["jobs"], from = 0) => {
    for (let i = from; ; i++) {
      await settle();
      if (!jobs[i]) return;
      jobs[i]!.done(`url${i}`);
    }
  };
  const what = (jobs: ReturnType<typeof engine>["jobs"]) => jobs.map((j) => j.what);

  it("draws the paused frame, then only what is just ahead, however long nothing happens", async () => {
    const { e, jobs, pruned } = engine();
    const q = new PictureQueue(vi.fn());
    const all = [0, 60, 120, 180, 240, 300].map(S);
    const w = work(e, { still: { frame: 130, key: "f130" }, stretches: all, playhead: 130 });
    q.set(w);
    await finish(jobs);
    expect(what(jobs)).toEqual(["frame 130", "120-180", "180-240", "240-300"]);
    expect(pruned).toEqual([]);
    q.set({ ...w, idle: true });
    await finish(jobs, 4);
    expect(jobs).toHaveLength(4);
    expect(pruned).toEqual([all.map((s) => s.key)]);
    expect(q.ready.size).toBe(3);
  });

  it("takes up what is on disk without drawing it", async () => {
    const { e, jobs } = engine(["s0", "s600"]);
    const q = new PictureQueue(vi.fn());
    q.set(work(e, { stretches: [S(0), S(60), S(600)] }));
    await finish(jobs);
    expect(what(jobs)).toEqual(["60-120"]);
    expect(q.ready.get("s600")).toBe("disk:s600");
  });

  it("stops while the graphics card is wanted elsewhere, draws a paused frame even then, and goes on after", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    const w = work(e, { stretches: [S(0), S(600)] });
    q.set(w);
    await settle();
    q.set({ ...w, resting: true });
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    expect(jobs).toHaveLength(1);
    q.set({ ...w, resting: true, still: { frame: 3, key: "f3" } });
    await finish(jobs, 1);
    expect(what(jobs)).toEqual(["0-60", "frame 3"]);
    q.set(w);
    await finish(jobs, 2);
    expect(what(jobs).slice(2)).toEqual(["0-60"]);
    expect(q.failed.size).toBe(0);
  });

  it("finishes a stretch the playhead has only just left, and leaves it for one further on or a paused frame", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    const w = work(e, { stretches: [S(0), S(60), S(120)], playhead: 0, still: null });
    q.set(w);
    await settle();
    expect(what(jobs)).toEqual(["0-60"]);
    q.set({ ...w, playhead: 60 });
    expect(jobs[0]!.signal.aborted).toBe(false);
    q.set({ ...w, playhead: 120 });
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    expect(what(jobs)).toEqual(["0-60", "120-180"]);
    q.set({ ...w, playhead: 180, still: { frame: 180, key: "f180" } });
    expect(jobs[1]!.signal.aborted).toBe(true);
  });

  it("playing, draws one at a time, and only what can be ready before it is reached", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    let at = 10;
    const w = work(e, { stretches: [0, 60, 120, 180, 240].map(S), playhead: 0, playing: { at: () => at, fps: 30 }, ahead: 600 });
    q.set(w);
    await settle();
    // Guessed at a second and a half, and a quarter to load: nothing before frame 62.5.
    expect(what(jobs)).toEqual(["120-180"]);
    // Drawn at once, it is taken to be quicker from then on.
    at = 100;
    await finish(jobs);
    expect(what(jobs)).toEqual(["120-180", "180-240", "240-300"]);
    // What was skipped is drawn once it no longer plays.
    q.set({ ...w, playing: null });
    await finish(jobs, 3);
    expect(what(jobs).slice(3)).toEqual(["0-60", "60-120"]);

    // Slower to draw than it looks ahead: it still draws, for the next time these seconds play.
    const slow = engine();
    new PictureQueue(vi.fn()).set(work(slow.e, { stretches: [0, 60, 120].map(S), playing: { at: () => 0, fps: 120 } }));
    await settle();
    expect(what(slow.jobs)).toEqual(["60-120"]);
  });

  it("without room, the farthest from the playhead give way", async () => {
    const { e, jobs, rooms, asked } = engine(["s600", "s1200"]);
    const q = new PictureQueue(vi.fn());
    const w = work(e, { stretches: [S(0), S(600), S(1200), S(1800)] });
    rooms.push({ removed: ["s1200"], fits: true });
    q.set(w);
    await finish(jobs);
    expect(asked[0]).toEqual(["s1200", "s600"]);
    expect([...q.ready.keys()]).toEqual(["s600", "s0"]);
    expect(what(jobs)).toEqual(["0-60"]);

    const none = engine();
    none.rooms.push({ removed: [], fits: false });
    const q2 = new PictureQueue(vi.fn());
    q2.set(work(none.e, { stretches: [S(0)] }));
    await settle();
    expect(q2.failed.get("s0")?.message).toBe(NO_ROOM);
  });

  it("stops a stretch for a new frame, takes it up again after, and draws only the latest frame of a scrub", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    const at = (frame: number | null) => q.set(work(e, { still: frame === null ? null : { frame, key: `f${frame}` }, stretches: [S(0)], playhead: frame ?? 0 }));
    at(null);
    await settle();
    at(1);
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    at(2);
    at(3);
    await finish(jobs, 1);
    expect(what(jobs)).toEqual(["0-60", "frame 1", "frame 3", "0-60"]);
    expect(q.failed.size).toBe(0);
  });

  it("stops a stretch an edit changed, and doesn't try a failed one again until something changes", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    q.set(work(e, { stretches: [S(0)] }));
    await settle();
    q.set(work({ ...e }, { stretches: [{ ...S(0), key: "edited" }] }));
    expect(jobs[0]!.signal.aborted).toBe(true);
    await settle();
    jobs[1]!.fail(new Error("gpu_memory"));
    await settle();
    expect(jobs).toHaveLength(2);
    expect(q.failed.get("edited")).toEqual({ message: "gpu_memory" });
    q.retry();
    await settle();
    expect(jobs).toHaveLength(3);
  });

  it("keeps each still in a file no other kept still is in, whichever draws fail", async () => {
    const { e, jobs } = engine();
    const q = new PictureQueue(vi.fn());
    const inFile = new Map<string, number>();
    for (let f = 0; f < 20; f++) {
      q.set(work(e, { still: { frame: f, key: `f${f}` } }));
      await settle();
      const job = jobs.at(-1)!;
      if (f % 9 === 4) job.fail(new Error("gpu_memory"));
      else {
        inFile.set(job.name, f);
        job.done(job.name);
      }
      await settle();
      for (const [key, url] of q.stills) expect(`f${inFile.get(url.split("?")[0]!)}`).toBe(key);
    }
    expect(q.stills.size).toBe(8);
    expect(inFile.size).toBe(8);
  });
});
