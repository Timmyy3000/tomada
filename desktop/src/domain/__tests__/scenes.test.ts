import { describe, expect, it } from "vitest";
import { applyEdit, clipEnd } from "../edits";
import type { Layer } from "../layers";
import { beyond, planScene, roomAt, scenesIn } from "../scenes";
import type { Moment } from "../moments";
import type { Clip, Cue, FilmScene, Sequence, Track } from "../types";
import { fileOf, filmOf, sceneId, sceneOf, versionId, versionOf } from "../versions";

// One frame a second, so the numbers are seconds of the film.
const track = (ref: string, more: Partial<Track> = {}) => ({ id: ref, ref, role: ref === "A3" ? "music" : ref.startsWith("V") ? "video" : "audio", ...more }) as Track;
const clip = (id: string, trackId: string, from: number, to: number, more: Partial<Clip> = {}): Clip => ({ id, trackId, assetId: "m", start: from, sourceIn: 0, duration: to - from, ...more });
const scene = (id: string, from: number, to: number, more: Partial<Clip> = {}) => clip(`c-${id}`, "V1", from, to, { scene: { id }, assetId: `sequence:${id}`, ...more });
const cue = (id: string, from: number, to: number, more: Partial<Cue> = {}): Cue => ({ id, start: from, end: to, text: id, ...more });
const words = (id: string, from: number, to: number, more: Partial<Layer> = {}) => ({ id, kind: "text", words: id, start: from, end: to, x: 0, y: 0, opacity: 100, ...more }) as Layer;
const has = (id: string, runs: number): FilmScene => ({ id, name: id, runs, layers: 1, clips: 1, sounds: 0 });

/** Scene 11 ends at 629. The first voice and the music go on under the cut, the second voice comes after it. */
const film = (more: Partial<Sequence> = {}): Sequence =>
  ({
    fps: 1,
    frame: { width: 1920, height: 1080 },
    tracks: ["V1", "A1", "A2", "A3"].map((t) => track(t)),
    scenes: [has("ten", 73), has("keeper", 58), has("weather", 44)],
    clips: [
      scene("ten", 498, 571),
      scene("keeper", 571, 629, { linkId: "k" }),
      clip("k-sound", "A1", 571, 629, { linkId: "k" }),
      scene("weather", 629, 673),
      clip("voice-1", "A2", 574, 668),
      clip("voice-2", "A2", 676, 790),
      clip("music", "A3", 318, 641),
    ],
    captions: { id: "cc", style: {}, cues: [cue("a", 600, 604), cue("b", 627, 631), cue("c", 640, 644), cue("d", 664, 668), cue("e", 675, 679), cue("f", 700, 704), cue("alone", 800, 803)] },
    layers: [words("before", 610, 616), words("after", 640, 650)],
    ...more,
  }) as unknown as Sequence;
const NEW = { type: "addScene", id: "dog", clipId: "c-dog", name: "New scene", at: 629, duration: 18 } as const;
const starts = (seq: Sequence) => Object.fromEntries([...seq.clips, ...seq.captions!.cues, ...(seq.layers ?? [])].map((o) => [o.id, o.start]));
const moved = (before: Sequence, after: Sequence) => {
  const [a, b] = [starts(before), starts(after)];
  return Object.fromEntries(Object.keys(a).filter((id) => a[id] !== b[id]).map((id) => [id, b[id]! - a[id]!]));
};

describe("room made in the film", () => {
  it("leaves the captions of a voice that runs across with that voice, and takes the later voice along with its own", () => {
    const before = film();
    const plan = planScene(before, NEW);
    // "e" begins a second before its voice; "after" and "alone" belong to nothing and go by their start.
    expect(moved(before, plan.film)).toEqual({ "c-weather": 18, "voice-2": 18, e: 18, f: 18, alone: 18, after: 18 });
    expect(plan.across.map((c) => c.id).sort()).toEqual(["music", "voice-1"]);
    expect(plan.problem).toBeNull();
    expect(scenesIn(plan.film).map((s) => [s.n, s.scene.id])).toEqual([[1, "ten"], [2, "keeper"], [3, "dog"], [4, "weather"]]);
  });

  it("goes by the start of a caption where no voice is under it, and music is no voice", () => {
    const before = film({ clips: film().clips.filter((c) => !c.id.startsWith("voice")) });
    expect(moved(before, planScene(before, NEW).film)).toMatchObject({ c: 18, d: 18, e: 18 });
    expect(moved(before, planScene(before, NEW).film)).not.toHaveProperty("b");
  });

  it("keeps linked picture and sound, and a whole group, together with what began first", () => {
    const base = film();
    const before = { ...base, clips: [...base.clips.filter((c) => c.id !== "voice-2"), clip("late", "V1", 700, 720, { linkId: "x" }), clip("early", "A2", 620, 640, { linkId: "x", trackId: "A1" }), clip("g", "A2", 680, 700, { group: "Town/House" })], layers: [words("title", 600, 610, { group: "Town" }), words("sub", 690, 699, { group: "Town/House" })] };
    const now = moved(before, planScene(before, NEW).film);
    for (const id of ["late", "early", "g", "title", "sub"]) expect(now).not.toHaveProperty(id);
  });

  it("moves a moment with the clip it follows, and with a moment what hangs on it", () => {
    const moments: Moment[] = [{ id: "word", at: 650, clip: "voice-1", follows: "the word" }, { id: "beat", at: 690 }];
    const before = film({ moments, layers: [words("on-word", 650, 655, { startsOn: { moment: "word", by: 0 } }), words("on-beat", 688, 695, { startsOn: { moment: "beat", by: -2 } })] });
    const after = planScene(before, NEW).film;
    expect(after.moments).toEqual([moments[0], { ...moments[1], at: 708 }]);
    expect(after.layers!.map((l) => [l.id, l.start, l.startsOn])).toEqual([["on-word", 650, { moment: "word", by: 0 }], ["on-beat", 706, { moment: "beat", by: -2 }]]);
  });

  it("asks for each caption which voice it has: the track they were made from, then a voice's, then any sound that isn't music or an effect", () => {
    const tracks = [track("V1"), track("A1", { role: "effects" }), track("A2"), track("A3", { role: "voiceover" })];
    const clips = [scene("keeper", 571, 629), scene("weather", 629, 673), clip("sea", "A1", 600, 700), clip("interview", "A2", 600, 660), clip("narrator", "A3", 640, 660)];
    const captions = (source?: string) => ({ id: "cc", style: {}, cues: [cue("asked", 630, 638), cue("told", 641, 645), cue("waves", 665, 669)], ...(source ? { source: { trackId: source, stamp: "" } } : {}) }) as never;
    const goes = (source?: string) => Object.keys(moved(film({ tracks, clips, captions: captions(source) }), planScene(film({ tracks, clips, captions: captions(source) }), NEW).film)).filter((id) => ["asked", "told", "waves"].includes(id));
    // The interview runs across and keeps its caption; the narrator comes later and takes theirs along.
    expect(goes()).toEqual(["told", "waves"]);
    // Made from the interview's track, both are its words.
    expect(goes("A2")).toEqual(["waves"]);
  });

  it("refuses where a dissolve would come apart", () => {
    const before = film({ clips: [...film().clips, clip("x", "A1", 600, 640, { trackId: "V1", linkId: "late" }), clip("y", "V1", 640, 660)], transitions: [{ id: "t", transition: "dissolve", from: "x", to: "y" }] as never });
    expect(planScene(before, NEW).problem).toMatch(/^A dissolve would come apart/);
  });

  it("can tell a clip, a caption and a text apart that have the same id", () => {
    const before = film({ captions: { id: "cc", style: {}, cues: [cue("music", 640, 644)] } as never, layers: [words("music", 640, 650)], clips: film().clips.filter((c) => c.id !== "voice-1") });
    const { goes } = roomAt(before, 629);
    expect([before.clips.find((c) => c.id === "music")!, before.captions!.cues[0]!, before.layers![0]!].map((o) => goes.has(o))).toEqual([false, true, true]);
  });
});

describe("a scene's place made as long as the scene", () => {
  const grown = (runs: number, more: Partial<Sequence> = {}) => film({ scenes: film().scenes!.map((s) => (s.id === "keeper" ? { ...s, runs } : s)), ...more });
  const FIT = { type: "fitScene", clipId: "c-keeper" } as const;

  it("grows with its sound, and what comes after makes room", () => {
    const before = grown(64);
    expect(beyond(scenesIn(before)[1]!)).toBe(6);
    const after = applyEdit(before, FIT, () => 900);
    expect(["c-keeper", "k-sound"].map((id) => clipEnd(after.clips.find((c) => c.id === id)!))).toEqual([635, 635]);
    expect(moved(before, after)).toEqual({ "c-weather": 6, "voice-2": 6, e: 6, f: 6, alone: 6, after: 6 });
    expect(beyond(scenesIn(after)[1]!)).toBe(0);
  });

  it("shrinks and closes the gap, but says so when a later voice would land on the one that stays", () => {
    const { film: after, problem } = planScene(grown(52), FIT);
    expect(problem).toBeNull();
    expect(after.clips.find((c) => c.id === "voice-2")!.start).toBe(670);
    // 14 back: the second voice would begin at 662, and the first ends at 668.
    expect(planScene(grown(44), FIT).problem).toBe("A later clip would land on one that stays. Move or shorten one of them first.");
    expect(planScene(grown(44), FIT, (c) => `“${c.id}”`).problem).toBe("“voice-2” would land on “voice-1”. Move or shorten one of them first.");
    expect(() => applyEdit(grown(44), FIT, () => 900)).toThrow("would land on");
  });

  it("changes nothing where a track, the captions or a text that has to go is locked", () => {
    const shut = (more: Partial<Sequence>) => planScene(grown(64, more), FIT).problem;
    expect(shut({ tracks: ["V1", "A1", "A2", "A3"].map((t) => track(t, t === "A2" ? { locked: true } : {})) })).toBe("A2 is locked, so its later clips can’t move along. Unlock it first.");
    expect(shut({ captions: { ...film().captions!, locked: true } })).toBe("The captions are locked, so later ones can’t move along. Unlock them first.");
    expect(shut({ layers: [words("after", 640, 650, { locked: true })] })).toBe("“after” is locked, so it can’t move along. Unlock it first.");
    // Nothing on it has to go.
    expect(shut({ tracks: ["V1", "A1", "A2", "A3"].map((t) => track(t, t === "A3" ? { locked: true } : {})) })).toBeNull();
  });

  it("goes from where the place begins in the scene", () => {
    const before = grown(64, { clips: film().clips.map((c) => (c.id === "c-keeper" ? { ...c, sourceIn: 10 } : c)) });
    expect(beyond(scenesIn(before)[1]!)).toBe(-4);
  });
});

describe("the id of a scene that is open", () => {
  it("names the film, its version and the scene, and each can be had from it", () => {
    const film = versionId("films/a b.toma", "short-cut");
    const id = sceneId(film, "The keeper?");
    expect([filmOf(id), sceneOf(id), fileOf(id), versionOf(id)]).toEqual([film, "The keeper?", "films/a b.toma", "short-cut"]);
    expect([sceneId(id, "two"), sceneId(id, null), sceneOf(film)]).toEqual([sceneId(film, "two"), film, null]);
    expect(versionId(id, "main")).toBe("films/a b.toma");
  });
});
