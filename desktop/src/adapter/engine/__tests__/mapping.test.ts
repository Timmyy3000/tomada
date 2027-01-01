import { DEFAULT_CAPTION_STYLE } from "../../../domain/captions";
import type { CaptionStyle } from "../../../domain/types";
import type { EditOp } from "../../../domain/edits";
import { sequenceDuration } from "../../../domain/edits";
import { insertOps } from "../../../features/timeline/editMath";
import { EngineClient } from "../engineClient";
import { FakeTransport } from "./fakeTransport";
import { CAPTION_FONT, CAPTION_FONT_CUE, deriveLinks, effectOp, transitionOp, UNSUPPORTED_EDITS, mediaFrames, newPlan, parseTrackId, pictureEnd, removeTrackUnsupported, toEngineOps, toMediaAsset, toSequence, movePermutation, trackMovesIn, trackMoves, withLocalTracks, type EditContext } from "../mapping";
import { pinOf } from "../previewAudio";
import { isRenderScrap, mediaPath, normalize, relativeTo, stripVerbatim, outsideWorkspace } from "../paths";
import { parseTime } from "../time";
import { mediaErrorMessage } from "../../../features/viewer/playback";
import type { EngineClip, EngineMedia, EngineTimeline } from "../wire";

const fps = parseTime("30");
const M = "a".repeat(64);
const media: EngineMedia = {
  hash: M,
  name: "clip.mp4",
  path: "media/clip.mp4",
  bytes: 1,
  video: { width: 320, height: 240, frame_rate: "30", frames: 60, start: "0", end: "2", codec: "h264" },
  audio: { sample_rate: 48000, channels: 1, samples: 96256, start: "0", end: "752/375", codec: "aac" },
};
const clip = (id: string, stream: "video" | "audio", track: number, start: string, duration: string, source_in = "0"): EngineClip => ({
  id,
  media: M,
  stream,
  track,
  start,
  duration,
  source_in,
});

function ctx(clips: EngineClip[], timeline: Partial<EngineTimeline> = {}): EditContext {
  const tl: EngineTimeline = { frame_rate: "30", audio_rate: 48000, clips, ...timeline };
  return { seq: toSequence(tl, { width: 1920, height: 1080 }, fps), clips: new Map(clips.map((c) => [c.id, c])), media: new Map([[M, media]]), fps };
}

describe("engine state -> UI", () => {
  it("maps tracks top to bottom: Vn..V1 then A1..An, ids equal refs, with audio settings", () => {
    const seq = ctx([clip("v", "video", 2, "0", "1"), clip("a", "audio", 0, "0", "1")], {
      audio_tracks: [{ track: 1, role: "music", muted: true, solo: false }],
    }).seq;
    expect(seq.tracks.map((t) => t.id)).toEqual(["V3", "V2", "V1", "A1", "A2"]);
    expect(seq.tracks.find((t) => t.id === "A2")).toMatchObject({ ref: "A2", role: "music", muted: true, initialRole: "audio" });
    expect(seq.fps).toBe(30);
    expect(seq.frame).toEqual({ width: 1920, height: 1080, backdrop: "#000000" });
  });

  it("marks a solo an older client stored in the engine as stale, not applied (0.17+ mixes ignore it)", () => {
    const seq = ctx([clip("a", "audio", 0, "0", "1")], { audio_tracks: [{ track: 0, role: "audio", muted: false, solo: true }] }).seq;
    expect(seq.tracks.find((t) => t.id === "A1")).toMatchObject({ soloed: false, storedSolo: true });
  });

  it("always shows V1 and A1", () => {
    expect(ctx([]).seq.tracks.map((t) => t.id)).toEqual(["V1", "A1"]);
  });

  it("maps clips to frames", () => {
    const [c] = ctx([clip("v", "video", 0, "1/10", "3/2", "1/2")]).seq.clips;
    expect(c).toEqual({ id: "v", trackId: "V1", assetId: M, start: 3, sourceIn: 15, duration: 45 });
  });

  it("links X with X-sound, and any picture and sound of one file at the same place (clips an agent made)", () => {
    const links = deriveLinks([
      clip("x", "video", 0, "0", "1"),
      clip("x-sound", "audio", 0, "5", "1"), // linked even when moved apart: the ids say so
      clip("vA", "video", 1, "3", "6", "1/2"),
      clip("aA", "audio", 1, "3", "6", "1/2"), // engine ids, same media, start, source in and duration
      clip("aA2", "audio", 2, "3", "6", "1/2"), // a second copy: one to one, so not linked
      clip("vB", "video", 2, "9", "1"),
      clip("aB", "audio", 3, "9", "1", "1/30"), // slipped by a frame: not linked
    ]);
    expect(links.get("x")).toBe("link-x");
    expect(links.get("x-sound")).toBe("link-x");
    expect(links.get("vA")).toBe("link-vA");
    expect(links.get("aA")).toBe("link-vA");
    expect(links.has("aA2")).toBe(false);
    expect(links.has("vB")).toBe(false);
    expect(links.has("aB")).toBe(false);
  });

  it("splits an agent's pair together by its link, and the right halves are a pair again", () => {
    const c = ctx([clip("vA", "video", 0, "0", "2"), clip("aA", "audio", 0, "0", "2")]);
    const ops = toEngineOps({ type: "split", clipIds: ["vA"], at: 30 }, c);
    expect(ops).toEqual([
      { op: "split_clip", id: "vA", frame: 30, new_id: "vA-30" },
      { op: "split_clip", id: "aA", frame: 30, new_id: "aA-30" },
    ]);
    // What the engine then holds: both halves at the same place, so both pairs stay linked.
    const after = deriveLinks([
      clip("vA", "video", 0, "0", "1"),
      clip("aA", "audio", 0, "0", "1"),
      clip("vA-30", "video", 0, "1", "1", "1"),
      clip("aA-30", "audio", 0, "1", "1", "1"),
    ]);
    expect(after.get("aA")).toBe("link-vA");
    expect(after.get("aA-30")).toBe("link-vA-30");
  });

  it("measures media from source 0 to the shorter stream's end, rounded down", () => {
    expect(mediaFrames(media, fps)).toBe(60);
    const { audio: _audio, ...pictureOnly } = media;
    expect(mediaFrames({ ...pictureOnly, video: { ...media.video!, end: "2001/1000" } }, fps)).toBe(60);
  });

  it("parses track ids", () => {
    expect(parseTrackId("V2")).toEqual({ stream: "video", track: 1 });
    expect(parseTrackId("A64")).toEqual({ stream: "audio", track: 63 });
    expect(parseTrackId("A65")).toBeNull();
    expect(parseTrackId("t-v1")).toBeNull();
  });
});

describe("where a film ends (the engine's timeline::end)", () => {
  const fps = parseTime("30");
  const clip = (stream: string, duration: string) => ({ stream, start: "0", duration });
  it("lets the picture decide over less than a frame of sound", () => {
    expect(pictureEnd([clip("video", "2"), clip("audio", "8001/4000")], [], fps)).toBe(60);
    expect(pictureEnd([clip("audio", "8001/4000")], [{ start: "1", duration: "1" }], fps)).toBe(60);
  });
  it("counts a frame of it and more, sound alone, and what ends in the same frame", () => {
    expect(pictureEnd([clip("video", "2"), clip("audio", "61/30")], [], fps)).toBeUndefined();
    expect(pictureEnd([clip("audio", "8001/4000")], [], fps)).toBeUndefined();
    expect(pictureEnd([clip("audio", "8001/4000")], [{ start: "1" }], fps)).toBeUndefined();
    expect(pictureEnd([clip("video", "201/100"), clip("audio", "202/100")], [], fps)).toBeUndefined();
    expect(pictureEnd([clip("video", "2"), clip("audio", "2")], [], fps)).toBeUndefined();
  });
  it("gives the sound of a play as many samples as the engine has", () => {
    const total = (rate: string, clips: { stream: string; start: string; duration: string }[], layers?: unknown) => pinOf("p", 1, { frame_rate: rate, audio_rate: 48000, clips } as unknown as EngineTimeline, undefined, undefined, layers).total;
    expect(total("30", [clip("video", "2"), clip("audio", "8001/4000")])).toBe(96000);
    // No whole second is where a frame of 29.97 ends: the film ends with the sixtieth.
    expect(total("30000/1001", [clip("video", "2"), clip("audio", "2033/1000")])).toBe(96096);
    expect(total("30000/1001", [clip("video", "2"), clip("audio", "2001/1000")])).toBe(96048);
    expect(total("30", [clip("video", "2"), clip("audio", "61/30")])).toBe(97600);
    // A layer that goes on after the last clip is part of it too.
    expect(total("30", [clip("audio", "2")], [{ start: "1", duration: "3" }])).toBe(192000);
  });
  it("is what the app shows, until an edit on its way makes the picture longer", () => {
    const seq = { ...toSequence({ frame_rate: "30", audio_rate: 48000, clips: [{ id: "v", media: "m", stream: "video", track: 0, start: "0", source_in: "0", duration: "2" }, { id: "s", media: "m", stream: "audio", track: 0, start: "0", source_in: "0", duration: "8001/4000" }] } as EngineTimeline, { width: 16, height: 9 }, fps, "film"), pictureEnd: 60 };
    expect(sequenceDuration(seq)).toBe(60);
    expect(sequenceDuration({ ...seq, clips: seq.clips.map((c) => (c.id === "v" ? { ...c, duration: 61 } : c)) })).toBe(61);
    expect(sequenceDuration({ ...seq, clips: seq.clips.map((c) => (c.id === "s" ? { ...c, duration: 90 } : c)) })).toBe(90);
  });
});

describe("UI edits -> engine ops", () => {
  it("inserts a linked pair as X and X-sound in one batch", () => {
    const base = { assetId: M, start: 30, sourceIn: 0, duration: 45, linkId: "l-1" };
    const ops = toEngineOps(
      {
        type: "batch",
        ops: [
          { type: "insert", id: "a1", clip: { ...base, trackId: "A1" } },
          { type: "insert", id: "c-1", clip: { ...base, trackId: "V1" } },
        ],
      },
      ctx([]),
    );
    expect(ops).toEqual([
      { op: "add_clip", id: "c-1-sound", media: M, stream: "audio", track: 0, start: "1", source_in: "0", duration: "3/2" },
      { op: "add_clip", id: "c-1", media: M, stream: "video", track: 0, start: "1", source_in: "0", duration: "3/2" },
    ]);
  });

  it("refuses inserts the engine can't hold", () => {
    const c = ctx([]);
    const clip = { assetId: M, start: 0, sourceIn: 0, duration: 1, trackId: "V1" };
    expect(() => toEngineOps({ type: "insert", id: "bad.id", clip }, c)).toThrow(/isn’t valid/);
    expect(() => toEngineOps({ type: "insert", id: "t", clip: { ...clip, assetId: "" } }, c)).toThrow(expect.objectContaining({ code: "unsupported" }));
    expect(() => toEngineOps({ type: "insert", id: "t", clip: { ...clip, trackId: "t-v1" } }, c)).toThrow(/no track/);
  });

  it("moves each clip by whole frames, front clip first, and changes track for one clip", () => {
    const c = ctx([clip("x", "video", 0, "0", "1"), clip("y", "video", 0, "1", "1")]);
    expect(toEngineOps({ type: "move", clipIds: ["x", "y"], delta: 6 }, c)).toEqual([
      { op: "move_clip", id: "y", delta_frames: 6 },
      { op: "move_clip", id: "x", delta_frames: 6 },
    ]);
    expect(toEngineOps({ type: "move", clipIds: ["x", "y"], delta: -6 }, c).map((o) => (o as { id: string }).id)).toEqual(["x", "y"]);
    expect(toEngineOps({ type: "move", clipIds: ["x"], delta: 0, tracks: { x: "V2" } }, c)).toEqual([{ op: "move_clip", id: "x", track: 1 }]);
    expect(() => toEngineOps({ type: "move", clipIds: ["x"], delta: 0, tracks: { x: "A1" } }, c)).toThrow(/can’t go on A1/);
    // Each clip can change row on its own; unlisted clips keep theirs.
    expect(toEngineOps({ type: "move", clipIds: ["x", "y"], delta: 6, tracks: { y: "V2" } }, c)).toEqual([
      { op: "move_clip", id: "y", delta_frames: 6, track: 1 },
      { op: "move_clip", id: "x", delta_frames: 6 },
    ]);
    expect(toEngineOps({ type: "move", clipIds: ["x"], delta: 0 }, c)).toEqual([]);
  });

  it("trims and deletes", () => {
    const c = ctx([clip("x", "video", 0, "0", "1")]);
    expect(toEngineOps({ type: "trim", clipId: "x", edge: "start", delta: 3 }, c)).toEqual([{ op: "trim_clip", id: "x", edge: "start", delta_frames: 3 }]);
    expect(toEngineOps({ type: "delete", clipIds: ["x"] }, c)).toEqual([{ op: "remove_clip", id: "x" }]);
    expect(() => toEngineOps({ type: "delete", clipIds: ["gone"] }, c)).toThrow(expect.objectContaining({ code: "not_found" }));
  });

  it("splits a linked pair with one split_clip each, keeping the pair", () => {
    const c = ctx([clip("x", "video", 0, "1/60", "2", "1/3"), clip("x-sound", "audio", 0, "1/60", "2", "1/3")]);
    const ops = toEngineOps({ type: "split", clipIds: ["x-sound", "x"], at: 30 }, c);
    expect(ops).toEqual([
      { op: "split_clip", id: "x", frame: 30, new_id: "x-30" },
      { op: "split_clip", id: "x-sound", frame: 30, new_id: "x-30-sound" },
    ]);
  });

  it("leaves sound with fades or level changes to the engine, which keeps them on their side of the cut", () => {
    const c = ctx([{ ...clip("s", "audio", 0, "0", "2"), fade_out: "1/2", gains: [{ id: "g", offset: "0", duration: "1", gain_db: -6 }] }]);
    expect(toEngineOps({ type: "split", clipIds: ["s"], at: 30 }, c)).toEqual([{ op: "split_clip", id: "s", frame: 30, new_id: "s-30" }]);
  });

  it("splits the linked partner too when only one half is asked for", () => {
    const c = ctx([clip("x", "video", 0, "0", "2"), clip("x-sound", "audio", 0, "0", "2")]);
    for (const ids of [["x"], ["x-sound"]]) {
      const ops = toEngineOps({ type: "split", clipIds: ids, at: 30 }, c);
      expect(ops.map((o) => (o as { new_id: string }).new_id)).toEqual(["x-30", "x-30-sound"]);
    }
  });

  it("sends audio mute/role to set_track and holds hidden/locked/colour/solo locally (solo never reaches an export)", () => {
    const c = ctx([]);
    const plan = newPlan(c);
    expect(toEngineOps({ type: "track", trackId: "A1", patch: { muted: true, soloed: true, role: "music", color: "teal", locked: true } }, c, plan)).toEqual([
      { op: "set_track", track: 0, muted: true, role: "music" },
    ]);
    expect(plan.local.get("A1")).toEqual({ soloed: true, color: "teal", locked: true });
    expect(() => toEngineOps({ type: "track", trackId: "V1", patch: { muted: true } }, c)).toThrow(expect.objectContaining({ code: "unsupported" }));
    // Values already in place ask for nothing (Reset to automatic on V1).
    expect(toEngineOps({ type: "track", trackId: "V1", patch: { role: "video", color: null } }, c)).toEqual([]);
  });

  it("reads track and master levels (0.18) and sends them as set_track gain_db and set_master_gain", () => {
    const c = ctx([clip("a", "audio", 0, "0", "1")], { audio_tracks: [{ track: 0, role: "audio", muted: false, solo: false, gain_db: -6 }], master_gain_db: -3 });
    expect(c.seq.tracks.find((t) => t.id === "A1")!.gainDb).toBe(-6);
    expect(c.seq.masterGainDb).toBe(-3);
    expect(toEngineOps({ type: "track", trackId: "A1", patch: { gainDb: 2.5 } }, c)).toEqual([{ op: "set_track", track: 0, gain_db: 2.5 }]);
    expect(toEngineOps({ type: "track", trackId: "A1", patch: { gainDb: -6 } }, c)).toEqual([]);
    expect(toEngineOps({ type: "master", gainDb: 0 }, c)).toEqual([{ op: "set_master_gain", gain_db: 0 }]);
    expect(toEngineOps({ type: "master", gainDb: -3 }, c)).toEqual([]);
    // Unset is 0: setting 0 on a track with no level asks for nothing.
    const plain = ctx([clip("a", "audio", 0, "0", "1")]);
    expect(plain.seq.masterGainDb).toBeUndefined();
    expect(toEngineOps({ type: "track", trackId: "A1", patch: { gainDb: 0 } }, plain)).toEqual([]);
    expect(() => toEngineOps({ type: "track", trackId: "V1", patch: { gainDb: -6 } }, plain)).toThrow(expect.objectContaining({ code: "unsupported" }));
  });

  it("maps caption edits to the 0.35.0 ops, frames as exact seconds, the bundled font left out (18)", () => {
    const c = ctx([], { captions: { cues: [{ id: "q1", start: "1", end: "2", text: "Hi." }] } });
    const style = { font: "DM Sans", weight: 600, size: 72, position: "bottom", background: "none", color: "#ffffff", outlineColor: "#000000", outline: 0 } as const;
    expect(
      toEngineOps(
        {
          type: "setCaptions",
          captions: { id: "cc", style: { ...style, background: "box" }, cues: [{ id: "q1", start: 30, end: 45, text: "Hi.", heard: "hi", style: { position: "top" } }], locked: true, source: { trackId: "A2", stamp: "s1" } },
        },
        c,
      ),
    ).toEqual([
      {
        op: "set_captions",
        captions: { cues: [{ id: "q1", start: "1", end: "3/2", text: "Hi.", heard: "hi", style: { position: "top" } }], style: { weight: 600, size: 72, position: "bottom", background: "box" }, locked: true, source: { track: 1, stamp: "s1" } },
      },
    ]);
    expect(toEngineOps({ type: "setCaptions", captions: null }, c)).toEqual([{ op: "set_captions", captions: null }]);
    expect(toEngineOps({ type: "cueText", cueId: "q1", text: "Hello." }, c)).toEqual([{ op: "update_cue", id: "q1", text: "Hello." }]);
    expect(toEngineOps({ type: "cueTime", cueId: "q1", end: 75 }, c)).toEqual([{ op: "update_cue", id: "q1", end: "5/2" }]);
    expect(toEngineOps({ type: "removeCue", cueId: "q1" }, c)).toEqual([{ op: "remove_cue", id: "q1" }]);
    expect(toEngineOps({ type: "captionStyle", patch: { size: 64, font: "DM Sans" } }, c)).toEqual([{ op: "set_caption_style", size: 64 }]);
    expect(toEngineOps({ type: "captionStyle", cueId: "q1", patch: { position: "top" } }, c)).toEqual([{ op: "set_caption_style", cue: "q1", position: "top" }]);
    expect(toEngineOps({ type: "captionStyle", cueId: "q1", patch: null }, c)).toEqual([{ op: "set_caption_style", cue: "q1", reset: true }]);
    expect(toEngineOps({ type: "captionStyle", patch: null }, c)).toEqual([{ op: "set_caption_style", reset: true }]);
    expect(toEngineOps({ type: "captionTrack", patch: { hidden: true } }, c)).toEqual([{ op: "set_caption_track", hidden: true }]);
    // A font the engine can't draw is refused here; an imported one (a media hash) goes through.
    expect(() => toEngineOps({ type: "captionStyle", patch: { font: "Manrope" } }, c)).toThrow(expect.objectContaining({ code: "unsupported", message: CAPTION_FONT }));
    expect(toEngineOps({ type: "captionStyle", patch: { font: M } }, c)).toEqual([{ op: "set_caption_style", font: M }]);
  });

  it("clears the font for DM Sans (null), sends nothing when it's already clear, and refuses what null can't say (0.36.1)", () => {
    const track = (style?: object, cue?: object) => ctx([], { captions: { cues: [{ id: "q1", start: "1", end: "2", text: "Hi.", ...(cue ? { style: cue } : {}) }], ...(style ? { style } : {}) } });
    const all = { type: "captionStyle", patch: { font: "DM Sans" } } as const;
    const one = { ...all, cueId: "q1" } as const;
    expect(toEngineOps(all, track({ font: M }))).toEqual([{ op: "set_caption_style", font: null }]);
    expect(toEngineOps(one, track(undefined, { font: M }))).toEqual([{ op: "set_caption_style", cue: "q1", font: null }]);
    expect(toEngineOps({ ...all, patch: { font: "DM Sans", size: 64 } }, track({ font: M }))).toEqual([{ op: "set_caption_style", size: 64, font: null }]);
    // Already DM Sans: nothing to clear, and the engine refuses an op that changes nothing.
    expect(toEngineOps(all, track())).toEqual([]);
    expect(toEngineOps(one, track())).toEqual([]);
    expect(toEngineOps(all, track(undefined, { font: M }))).toEqual([]);
    // On a cue null shows the track's font, so it can't mean DM Sans while the track has an imported one.
    for (const c of [track({ font: M }), track({ font: M }, { font: M })]) {
      expect(() => toEngineOps(one, c)).toThrow(expect.objectContaining({ code: "unsupported", message: CAPTION_FONT_CUE }));
    }
  });

  it("maps a caption's colour and outline, and leaves no trace of them where they are as every track begins (0.50.0)", () => {
    const cue = { id: "q1", start: "1", end: "2", text: "Hi." };
    const c = ctx([], { captions: { cues: [{ ...cue, style: { outline_width: 0 } }], style: { color: "#ffd400", outline_width: 8 } } });
    expect(c.seq.captions!.style).toMatchObject({ color: "#ffd400", outlineColor: "#000000", outline: 8 });
    expect(c.seq.captions!.cues[0]!.style).toEqual({ outline: 0 });
    const style = (patch: Partial<CaptionStyle>, cueId?: string) => toEngineOps({ type: "captionStyle", ...(cueId ? { cueId } : {}), patch }, c);
    expect(style({ outlineColor: "#cc0000", outline: 4 })).toEqual([{ op: "set_caption_style", outline_color: "#cc0000", outline_width: 4 }]);
    // Back to white or to no outline: the track's is cleared, one caption's says so over the track's.
    expect(style({ color: "#ffffff" })).toEqual([{ op: "set_caption_style", color: null }]);
    expect(style({ outline: 0 })).toEqual([{ op: "set_caption_style", outline_width: null }]);
    expect(style({ color: "#ffffff" }, "q1")).toEqual([{ op: "set_caption_style", cue: "q1", color: "#ffffff" }]);
    const whole = (look: Partial<CaptionStyle>) => (toEngineOps({ type: "setCaptions", captions: { ...c.seq.captions!, style: { ...DEFAULT_CAPTION_STYLE, ...look }, cues: [] } }, c)[0] as { captions: { style: object } }).captions.style;
    expect(whole({})).toEqual({ weight: 600, size: 72, position: "bottom", background: "none" });
    expect(whole({ outline: 6 })).toEqual({ weight: 600, size: 72, position: "bottom", background: "none", outline_width: 6 });
  });

  it("keeps a look, a place of its own and the words' times, which the app doesn't write itself", () => {
    const own = { size: 90, position: { x: 960, y: 800 }, look: "pop" as const, highlight: "#ff8800" };
    const c = { ...ctx([], { captions: { cues: [{ id: "q1", start: "1/3", end: "2", text: "Here we go", words: ["0", "1/5", "13/25"], style: { look: "box" } }], style: own } }), spokenWord: true };
    const track = c.seq.captions!;
    expect(track.style).toMatchObject(own);
    // From the first frame that begins when it is spoken: at 10, 16 and 25.6 of them.
    expect(track.cues[0]).toMatchObject({ start: 10, words: [0, 6, 16], style: { look: "box" } });
    // Sent back whole: the engine has the times of a cue it knows, finer than here.
    const back = (toEngineOps({ type: "setCaptions", captions: { ...track, cues: [...track.cues, { id: "new", start: 90, end: 120, text: "And stop", words: [0, 40] }] } }, { ...c, cues: [{ id: "q1", start: "1/3", end: "2", text: "Here we go" }] })[0] as unknown as { captions: { cues: object[]; style: object } }).captions;
    expect(back.style).toMatchObject(own);
    expect(back.cues[0]).toEqual({ id: "q1", start: "1/3", end: "2", text: "Here we go", style: { look: "box" } });
    // One that lies between two frames stays there, or its words would come a frame later.
    const between = ctx([], { captions: { cues: [{ id: "q1", start: "101/100", end: "201/100", text: "Here", words: ["0"] }] } });
    const sent = (toEngineOps({ type: "setCaptions", captions: between.seq.captions! }, { ...between, cues: [{ id: "q1", start: "101/100", end: "201/100", text: "Here" }] })[0] as unknown as { captions: { cues: object[] } }).captions;
    expect(sent.cues[0]).toMatchObject({ start: "101/100", end: "201/100" });
    // One made here from speech brings its own, each while it is there.
    expect(back.cues[1]).toMatchObject({ id: "new", words: ["0", "29/30"] });
    expect(toEngineOps({ type: "captionStyle", patch: { look: "color", highlight: "#00ff00" } }, c)).toEqual([{ op: "set_caption_style", look: "color", highlight: "#00ff00" }]);
    // Off for all is as it began; off for one says so over the others.
    expect(toEngineOps({ type: "captionStyle", patch: { look: "none" } }, c)).toEqual([{ op: "set_caption_style", look: null }]);
    expect(toEngineOps({ type: "captionStyle", cueId: "q1", patch: { look: "none" } }, c)).toEqual([{ op: "set_caption_style", cue: "q1", look: "none" }]);
    expect(toEngineOps({ type: "captionStyle", patch: { position: "top" } }, c)).toEqual([{ op: "set_caption_style", position: "top" }]);
  });

  it("leaves out a cue style with no field left in set_captions, which the engine refuses", () => {
    const captions = { id: "cc", style: { font: "DM Sans", weight: 600, size: 72, position: "bottom", background: "none", color: "#ffffff", outlineColor: "#000000", outline: 0 }, cues: [{ id: "q1", start: 0, end: 30, text: "Hi.", style: { font: "DM Sans" } }] } as const;
    const [op] = toEngineOps({ type: "setCaptions", captions: { ...captions, cues: [...captions.cues] } }, ctx([]));
    expect(op).toMatchObject({ op: "set_captions" });
    expect((op as { captions: { cues: object[] } }).captions.cues).toEqual([{ id: "q1", start: "0", end: "1", text: "Hi." }]);
  });

  it("reads the caption track in frames: a cue shows from the first frame starting in it, like the engine's first_frame", () => {
    const seq = ctx([], {
      captions: {
        cues: [
          { id: "q1", start: "1", end: "37/15", text: "Welcome back.", heard: "Welcome back" },
          { id: "q2", start: "251/100", end: "4", text: "Two", style: { position: "top", font: M } },
        ],
        style: { size: 64, background: "box" },
        hidden: true,
        source: { track: 0, stamp: "s" },
      },
    }).seq;
    expect(seq.captions).toEqual({
      id: "cc",
      cues: [
        { id: "q1", start: 30, end: 74, text: "Welcome back.", heard: "Welcome back", words: [0, 27] },
        { id: "q2", start: 76, end: 120, text: "Two", words: [0], style: { position: "top", font: M } },
      ],
      style: { font: "DM Sans", weight: 600, size: 64, position: "bottom", background: "box", color: "#ffffff", outlineColor: "#000000", outline: 0 },
      hidden: true,
      source: { trackId: "A1", stamp: "s" },
    });
    expect(ctx([]).seq.captions).toBeUndefined();
  });

  it("refuses property edits", () => {
    const ops: EditOp[] = [
      { type: "props", clipIds: ["x"], patch: {} },
      { type: "frame", patch: { width: 10 } },
      { type: "keyframe", clipId: "x", target: { property: "volume" }, at: 0, set: { value: -6 } },
    ];
    for (const op of ops) {
      expect(() => toEngineOps(op, ctx([]))).toThrow(expect.objectContaining({ code: "unsupported" }));
    }
  });
});


describe("paths", () => {
  it("strips the Windows verbatim prefix and normalizes", () => {
    expect(stripVerbatim("\\\\?\\C:\\Work\\a.mp4")).toBe("C:\\Work\\a.mp4");
    expect(stripVerbatim("\\\\?\\UNC\\host\\share\\a")).toBe("\\\\host\\share\\a");
    expect(normalize("/w/./x/../a.mp4")).toBe("/w/a.mp4");
  });
  it("finds paths inside the root only", () => {
    expect(relativeTo("/w/root", "/w/root/media/a.mp4")).toBe("media/a.mp4");
    expect(relativeTo("/w/root/", "/w/root/media/../a.mp4")).toBe("a.mp4");
    expect(relativeTo("/w/root", "/w/root/../etc/passwd")).toBeNull();
    expect(relativeTo("/w/root", "/w/rootless/a.mp4")).toBeNull();
    expect(relativeTo("\\\\?\\C:\\Work", "c:\\work\\media\\a.mp4")).toBe("media/a.mp4");
  });
});

describe("new rows from placement", () => {
  const row = (id: string, ref: string) => ({ id, ref, role: ref[0] === "V" ? "video" : "audio", initialRole: ref[0] === "V" ? "video" : "audio", hidden: false, muted: false, locked: false, soloed: false, color: null }) as const;

  it("adds the next row with no engine op and resolves it for the ops that follow", () => {
    const c = ctx([clip("x", "video", 0, "0", "1")]);
    const ops = toEngineOps(
      {
        type: "batch",
        ops: [
          { type: "addTrack", track: row("t-v2", "V2"), index: 0 },
          { type: "move", clipIds: ["x"], delta: 0, tracks: { x: "t-v2" } },
        ],
      },
      c,
    );
    expect(ops).toEqual([{ op: "move_clip", id: "x", track: 1 }]);
  });

  it("gives a sound row made for a voice its role, before the voice is on it", () => {
    const c = ctx([clip("x-sound", "audio", 0, "0", "1")]);
    const add = (role: "dialogue" | "audio") => ({ type: "addTrack", track: { ...row("t-a2", "A2"), role, initialRole: role }, index: 1 }) as const;
    const ops = toEngineOps({ type: "batch", ops: [add("dialogue"), { type: "move", clipIds: ["x-sound"], delta: 0, tracks: { "x-sound": "t-a2" } }] }, c);
    expect(ops).toEqual([{ op: "set_track", track: 1, role: "dialogue" }, { op: "move_clip", id: "x-sound", track: 1 }]);
    expect(toEngineOps(add("audio"), c)).toEqual([]);
    const muted = { ...add("dialogue"), track: { ...add("dialogue").track, muted: true } };
    expect(toEngineOps(muted, ctx([clip("x-sound", "audio", 0, "0", "1")]))).toEqual([{ op: "set_track", track: 1, role: "dialogue", muted: true }]);
  });

  it("refuses a row the engine can't number", () => {
    const c = ctx([clip("x", "video", 0, "0", "1")]);
    expect(() => toEngineOps({ type: "addTrack", track: row("t-v5", "V5"), index: 0 }, c)).toThrow(/only add a track/);
  });
});

describe("removeTrack (engine tracks are implicit and numbered)", () => {
  const clips = [
    clip("top", "video", 2, "0", "1"),
    clip("mid", "video", 1, "0", "1"),
    clip("x", "video", 0, "0", "1"),
    clip("x-sound", "audio", 0, "0", "1"),
    clip("last", "audio", 1, "0", "1"),
    clip("last2", "audio", 1, "2", "1"),
  ];

  it("deletes the topmost picture track by removing its clips, with no renumbering", () => {
    const c = ctx(clips);
    expect(removeTrackUnsupported(c.seq, "V3")).toBeNull();
    expect(toEngineOps({ type: "removeTrack", trackId: "V3" }, c)).toEqual([{ op: "remove_clip", id: "top" }]);
  });

  it("deletes the bottommost sound track the same way", () => {
    const c = ctx(clips);
    expect(removeTrackUnsupported(c.seq, "A2")).toBeNull();
    expect(toEngineOps({ type: "removeTrack", trackId: "A2" }, c)).toEqual([
      { op: "remove_clip", id: "last" },
      { op: "remove_clip", id: "last2" },
    ]);
  });

  it("refuses a track between others, with the reason the UI shows", () => {
    const c = ctx(clips);
    const why = "The engine can’t remove a track between others yet";
    expect(removeTrackUnsupported(c.seq, "V2")).toBe(why);
    expect(removeTrackUnsupported(c.seq, "A1")).toBe(why);
    expect(() => toEngineOps({ type: "removeTrack", trackId: "V2" }, c)).toThrow(why);
    expect(() => toEngineOps({ type: "removeTrack", trackId: "A1" }, c)).toThrow(why);
  });

  it("unlinks a partner on another track by removing only this track's clip (links come from ids)", () => {
    const c = ctx([clip("x", "video", 1, "0", "1"), clip("y", "video", 0, "0", "1"), clip("x-sound", "audio", 0, "0", "1")]);
    expect(toEngineOps({ type: "removeTrack", trackId: "V2" }, c)).toEqual([{ op: "remove_clip", id: "x" }]);
    // What the engine then holds: the sound stays, no longer linked, not even to y of the same file at the same place.
    expect(deriveLinks([clip("y", "video", 0, "0", "1"), clip("x-sound", "audio", 0, "0", "1")]).size).toBe(0);
  });

  it("the engine client reports the reason per track, so the menu shows the item as unavailable", () => {
    const client = new EngineClient(new FakeTransport(), "/ws");
    const { seq } = ctx(clips);
    expect(client.unsupported("removeTrack")).toBeNull();
    expect(client.unsupportedEdit({ type: "removeTrack", trackId: "V3" }, seq)).toBeNull();
    expect(client.unsupportedEdit({ type: "removeTrack", trackId: "V2" }, seq)).toBe("The engine can’t remove a track between others yet");
    expect(client.unsupportedEdit({ type: "batch", ops: [{ type: "removeTrack", trackId: "A1" }] }, seq)).toBe("The engine can’t remove a track between others yet");
  });

  it("refuses the bottom sound track while the engine holds its settings", () => {
    const c = ctx(clips, { audio_tracks: [{ track: 1, role: "music", muted: false, solo: false }] });
    expect(removeTrackUnsupported(c.seq, "A2")).toMatch(/mute, level and role/);
    const levelled = ctx(clips, { audio_tracks: [{ track: 1, role: "audio", muted: false, solo: false, gain_db: -6 }] });
    expect(removeTrackUnsupported(levelled.seq, "A2")).toMatch(/mute, level and role/);
  });
});

describe("insert at the playhead through the shared placement rule", () => {
  const asset = { id: M, name: "clip.mp4", kind: "video" as const, duration: 60, hasAudio: true, status: "ready" as const, addedAt: 0 };

  it("keeps a linked pair linked when both land on rows added in the same edit", () => {
    const c = ctx([clip("x", "video", 0, "0", "1"), clip("x-sound", "audio", 0, "0", "1")]);
    const r = insertOps(c.seq, asset, 0, 0, 30);
    if (!r.ok) throw new Error(r.reason);
    const ops = toEngineOps(r.op, c);
    const pic = r.clipIds[0]!;
    expect(ops).toEqual([
      { op: "add_clip", id: pic, media: M, stream: "video", track: 1, start: "0", source_in: "0", duration: "1" },
      { op: "add_clip", id: `${pic}-sound`, media: M, stream: "audio", track: 1, start: "0", source_in: "0", duration: "1" },
    ]);
  });

  it("uses free existing tracks first and adds no row", () => {
    const c = ctx([clip("x", "video", 0, "0", "1"), clip("y", "video", 1, "2", "1")]);
    const r = insertOps(c.seq, asset, 0, 0, 30);
    if (!r.ok) throw new Error(r.reason);
    expect(toEngineOps(r.op, c).map((o) => (o.op === "add_clip" ? [o.stream, o.track] : o.op))).toEqual([
      ["video", 1],
      ["audio", 0],
    ]);
  });
});

describe("clip placement from the engine (0.14.0), read only", () => {
  it("reads transform and framing in the app's units and leaves stretch and unset fields out", () => {
    const placed = { ...clip("p", "video", 0, "0", "1"), transform: { x: 12, y: -4, scale: 0.5, opacity: 0.25 }, framing: "fill" as const };
    const plain = { ...clip("q", "video", 0, "1", "1"), framing: "stretch" as const };
    const [a, b] = toSequence({ frame_rate: "30", audio_rate: 48000, clips: [placed, plain] }, { width: 1920, height: 1080 }, fps).clips;
    expect(a).toMatchObject({ transform: { x: 12, y: -4, scale: 50, opacity: 25 }, framing: "fill" });
    expect(a!.transform).not.toHaveProperty("rotation");
    expect(b).not.toHaveProperty("transform");
    expect(b).not.toHaveProperty("framing");
  });
});

describe("media outside the first root (contract 0.15: MediaInfo.path is absolute there)", () => {
  const root = "C:\\Users\\me\\Tomada";
  it("uses an absolute path as it is, without the \\\\?\\ prefix; a relative one joins the root", () => {
    expect(mediaPath(root, "media/a.mp4")).toBe("C:\\Users\\me\\Tomada\\media\\a.mp4");
    expect(mediaPath(root, "\\\\?\\D:\\Footage\\b.mp4")).toBe("D:\\Footage\\b.mp4");
    expect(mediaPath(root, "\\\\?\\UNC\\nas\\share\\c.mp4")).toBe("\\\\nas\\share\\c.mp4");
    expect(mediaPath("/home/me/Tomada", "/srv/footage/d.mp4")).toBe("/srv/footage/d.mp4");
  });

  it("plays a file from its real place once it is allowed, and names a missing one there", () => {
    const m: EngineMedia = { hash: "h".repeat(64), name: "b.mp4", path: "\\\\?\\D:\\Footage\\b.mp4", bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 30, start: "0", end: "1", codec: "h264" } };
    const urls: string[] = [];
    const mediaUrl = (abs: string) => (urls.push(abs), `asset://${abs}`);
    const at = (state: "ask" | "refused" | "ready" | "missing") => toMediaAsset(m, parseTime("30"), { root, addedAt: 0, present: state !== "missing", answer: { state, network: false }, mediaUrl });
    const a = at("missing");
    expect([at("ask").url, at("refused").url, a.url, urls.length]).toEqual([undefined, undefined, undefined, 0]);
    expect(at("ready").url).toBe("asset://D:\\Footage\\b.mp4");
    expect(a.statusDetail).toBe("Not found at D:\\Footage\\b.mp4. Put it back, or choose Locate… to show where it is now.");
  });

  it("says a file outside the workspace folder can't be previewed, instead of showing it ready", () => {
    const m: EngineMedia = { hash: "h".repeat(64), name: "b.mp4", path: "\\\\?\\D:\\Footage\\b.mp4", bytes: 1, video: { width: 1920, height: 1080, frame_rate: "30", frames: 30, start: "0", end: "1", codec: "h264" } };
    const a = toMediaAsset(m, parseTime("30"), { root, addedAt: 0, present: true });
    expect(a.status).toBe("noPreview");
    expect(a.statusDetail).toBe("Preview and export in this app can’t read files outside C:\\Users\\me\\Tomada. Choose Copy into workspace in Media to use it.");
    expect(mediaErrorMessage(a)).toBe(`Can’t play b.mp4. ${a.statusDetail}`);
    expect(toMediaAsset({ ...m, path: "media/b.mp4" }, parseTime("30"), { root, addedAt: 0, present: true }).status).toBe("ready");
    // A whole path is outside only when it isn't under the root (another server's extra root can be this one).
    expect(toMediaAsset({ ...m, path: "\\\\?\\C:\\Users\\me\\Tomada\\media\\b.mp4" }, parseTime("30"), { root, addedAt: 0, present: true }).status).toBe("ready");
    expect(toMediaAsset({ ...m, path: "c:/users/me/tomada/media/b.mp4" }, parseTime("30"), { root, addedAt: 0, present: true }).status).toBe("ready");
  });
});

describe("what is inside the project's folder", () => {
  it("is a plain relative path that stays there, or a plain path under it; any other spelling is asked about", () => {
    const root = "C:\\Users\\me\\Tomada";
    for (const p of ["media/a.mp4", "media\\a.mp4", "./media/a.mp4", "media/x/../a.mp4", "take 1. (2).mp4", "C:\\Users\\me\\Tomada\\a.mp4", "c:/users/ME/tomada/a.mp4", "\\\\?\\C:\\Users\\me\\Tomada\\a.mp4"]) expect([p, outsideWorkspace(root, p)]).toEqual([p, false]);
    for (const p of [
      "\\\\server\\share\\a.mp4", "//server/share/a.mp4", "\\\\?\\UNC\\server\\share\\a.mp4", "\\\\?\\unc\\server\\share\\a.mp4", "//?/UNC/server/share/a.mp4", "\\/server/share/a.mp4",
      "\\\\?\\GLOBALROOT\\Device\\Mup\\server\\share\\a.mp4", "\\\\.\\pipe\\a.mp4", "\\??\\UNC\\server\\share\\a.mp4", "\\\\?\\Volume{1}\\a.mp4",
      "../a.mp4", "media/../../a.mp4", "media/.. /.. /a.mp4", "D:\\a.mp4", "C:a.mp4", "D:a.mp4", "\\a.mp4", "/a.mp4", "a.mp4:b.mp4", "C:\\Users\\me\\Tomada\\..\\x\\a.mp4", "C:\\Users\\me\\Tomada 2\\a.mp4",
    ]) expect([p, outsideWorkspace(root, p)]).toEqual([p, true]);
    expect(outsideWorkspace("/home/me/Tomada", "/home/me/Tomada/a.mp4")).toBe(false);
    expect(outsideWorkspace("/home/me/Tomada", "//home/me/Tomada/a.mp4")).toBe(true);
    expect(mediaPath(root, "../x.mp4")).toBe("C:\\Users\\me\\x.mp4");
    expect(mediaPath(root, "\\\\?\\GLOBALROOT\\Device\\a.mp4")).toBe("\\\\?\\GLOBALROOT\\Device\\a.mp4");
  });
});

describe("isRenderScrap", () => {
  it("matches only the engine's scratch files for that export", () => {
    expect(isRenderScrap(".First Cut.mp4.4120-0.tmp", "First Cut.mp4")).toBe(true);
    expect(isRenderScrap(".First Cut.mp4.4120-3.side.tmp", "First Cut.mp4")).toBe(true);
    expect(isRenderScrap("First Cut.mp4", "First Cut.mp4")).toBe(false);
    expect(isRenderScrap(".First Cut-1.mp4.4120-0.tmp", "First Cut.mp4")).toBe(false);
    expect(isRenderScrap(".First Cut.mp4.notes.tmp", "First Cut.mp4")).toBe(false);
  });
});

describe("project settings -> engine ops (23)", () => {
  it("reads name, rates and target off the timeline", () => {
    const tl: EngineTimeline = { frame_rate: "24000/1001", audio_rate: 44100, target_duration: "90", clips: [] };
    expect(toSequence(tl, { width: 1080, height: 1920 }, parseTime("24000/1001"), "Teaser")).toMatchObject({ rate: "24000/1001", audioRate: 44100, target: 90, title: "Teaser" });
  });

  it("sends only what changes, in one batch, and clears with the bare op", () => {
    const c = ctx([], { target_duration: "30" });
    c.seq = { ...c.seq, title: "Old" };
    expect(toEngineOps({ type: "settings", patch: { title: "Old", width: 1920, height: 1080, rate: "30", audioRate: 48000, target: 30 } }, c)).toEqual([]);
    expect(toEngineOps({ type: "settings", patch: { title: "New", height: 1920, rate: "25", target: 90.5 } }, c)).toEqual([
      { op: "set_project_name", name: "New" },
      { op: "set_canvas", width: 1920, height: 1920 },
      { op: "set_timeline_rates", frame_rate: "25" },
      { op: "set_target_duration", duration: "181/2" },
    ]);
    expect(toEngineOps({ type: "settings", patch: { title: null, audioRate: 96000, target: null } }, c)).toEqual([
      { op: "set_project_name" },
      { op: "set_timeline_rates", audio_rate: 96000 },
      { op: "set_target_duration" },
    ]);
  });
});

describe("track reorder (22H)", () => {
  it("moves a track among its kind as one move_track, and refuses across kinds", () => {
    const c = ctx([clip("v", "video", 0, "0", "1"), clip("a", "audio", 0, "0", "1"), clip("b", "audio", 2, "0", "1")]);
    expect(toEngineOps({ type: "moveTrack", trackId: "A3", to: "A1" }, c)).toEqual([{ op: "move_track", stream: "audio", from: 2, to: 0 }]);
    expect(toEngineOps({ type: "moveTrack", trackId: "A1", to: "A1" }, c)).toEqual([]);
    expect(() => toEngineOps({ type: "moveTrack", trackId: "A1", to: "V1" }, c)).toThrow("A track moves only among tracks of its kind.");
  });

  it("knows exactly what a move_track renumbers, empty tracks included", () => {
    expect(movePermutation("audio", 2, 0)).toEqual(new Map([["A3", "A1"], ["A1", "A2"], ["A2", "A3"]]));
    expect(movePermutation("audio", 0, 2)).toEqual(new Map([["A1", "A3"], ["A3", "A2"], ["A2", "A1"]]));
    expect(movePermutation("video", 1, 2)).toEqual(new Map([["V2", "V3"], ["V3", "V2"]]));
    expect(movePermutation("audio", 1, 1)).toEqual(new Map());
  });

  it("finds tracks that traded places, and nothing for an ordinary clip move", () => {
    const before = [clip("a", "audio", 0, "0", "1"), clip("b", "audio", 1, "0", "1"), clip("c", "audio", 2, "0", "1"), clip("d", "audio", 2, "1", "1")];
    const at = (moves: Record<string, number>) => before.map((c) => ({ ...c, track: moves[c.id] ?? c.track }));
    // A3 to the top: A1 and A2 shift down.
    expect(trackMoves(before, at({ c: 0, d: 0, a: 1, b: 2 }))).toEqual(new Map([["A3", "A1"], ["A1", "A2"], ["A2", "A3"]]));
    expect(trackMoves(before, before)).toEqual(new Map());
    // One clip of A3 dragged to A1: not a track move.
    expect(trackMoves(before, at({ c: 0 }))).toEqual(new Map());
    // A1's only clip to an empty A4: the clips can't show what the empty track did, so no guess (own moves use
    // movePermutation).
    expect(trackMoves(before, at({ a: 3 }))).toEqual(new Map());
    // A clip removed: not a reorder.
    expect(trackMoves(before, before.slice(1))).toEqual(new Map());
  });
});

describe("clip volume (10D)", () => {
  it("whole-clip gain is one set_clip_gain, nothing when unchanged; a level change is set_gain by its id", () => {
    const c = ctx([{ ...clip("s", "audio", 0, "0", "6"), gain_db: -4, gains: [{ id: "lift", offset: "2", duration: "2", gain_db: 6, ramp: "1/2" }] }, clip("v", "video", 0, "0", "6")]);
    expect(toEngineOps({ type: "clipGain", clipId: "s", gainDb: 0 }, c)).toEqual([{ op: "set_clip_gain", clip: "s", gain_db: 0 }]);
    expect(toEngineOps({ type: "clipGain", clipId: "s", gainDb: -4 }, c)).toEqual([]);
    expect(toEngineOps({ type: "levelChange", clipId: "s", change: { id: "lift", offset: 1.5, duration: 2.5, gainDb: 10, ramp: 0.7 } }, c)).toEqual([
      { op: "set_gain", clip: "s", id: "lift", offset: "3/2", duration: "5/2", gain_db: 10, ramp: "7/10" },
    ]);
    expect(() => toEngineOps({ type: "clipGain", clipId: "v", gainDb: 3 }, c)).toThrow("Only a sound clip has a volume.");
    // A gain-only drag on a change made in frames sends its times back exactly: "1/3", not "333/1000".
    const thirds = ctx([{ ...clip("s", "audio", 0, "0", "6"), gains: [{ id: "agent", offset: "1/3", duration: "2/3", gain_db: -6, ramp: "1/30" }] }]);
    const kept = thirds.seq.clips[0]!.levels!.gains[0]!;
    expect(toEngineOps({ type: "levelChange", clipId: "s", change: { ...kept, id: "agent", gainDb: 3 } }, thirds)).toEqual([
      { op: "set_gain", clip: "s", id: "agent", offset: "1/3", duration: "2/3", gain_db: 3, ramp: "1/30" },
    ]);
    // The engine's id comes through to the clip's levels, so the line can edit that change.
    expect(c.seq.clips.find((x) => x.id === "s")!.levels!.gains[0]).toMatchObject({ id: "lift", offset: 2, ramp: 0.5 });
  });
});

describe("effects (group 17 contract preview)", () => {
  it("refuses past the stacked blur cap before sending, as invalid_op in plain words", () => {
    const full = { ...clip("p", "video", 0, "0", "1"), effects: [100, 100, 100].map((radius, i) => ({ id: `fx${i + 1}`, effect: "blur" as const, radius, ...(i === 2 ? { bypass: true } : {}) })) };
    const c = ctx([full]);
    expect(toEngineOps({ type: "addEffect", clipId: "p", effect: { id: "fx4", effect: "blur", radius: 80 } }, c)).toEqual([{ op: "add_effect", clip: "p", effect: "blur", radius: 80, id: "fx4" }]);
    expect(() => toEngineOps({ type: "addEffect", clipId: "p", effect: { id: "fx4", effect: "blur", radius: 92 } }, c)).toThrow("This clip’s blur is already at its limit.");
    expect(() => toEngineOps({ type: "removeEffect", clipId: "p", id: "fx9" }, c)).toThrow(expect.objectContaining({ code: "invalid_op", message: "That effect isn’t on this clip any more." }));
  });

  it("maps each effect op to its engine op, one to one", () => {
    expect(effectOp({ type: "addEffect", clipId: "product", effect: { id: "fx1", effect: "blur", radius: 12 } })).toEqual({ op: "add_effect", clip: "product", effect: "blur", radius: 12, id: "fx1" });
    expect(effectOp({ type: "addEffect", clipId: "product", effect: { id: "fx2", effect: "blur", radius: 4 }, index: 0 })).toEqual({ op: "add_effect", clip: "product", effect: "blur", radius: 4, id: "fx2", index: 0 });
    expect(effectOp({ type: "updateEffect", clipId: "product", id: "fx1", patch: { radius: 8, bypass: true } })).toEqual({ op: "update_effect", clip: "product", id: "fx1", radius: 8, bypass: true });
    expect(effectOp({ type: "removeEffect", clipId: "product", id: "fx1" })).toEqual({ op: "remove_effect", clip: "product", id: "fx1" });
  });

  it("reads a clip's effect stack in order, and leaves bypass false and empty stacks out", () => {
    const fx = { ...clip("p", "video", 0, "0", "1"), effects: [{ id: "fx1", effect: "blur" as const, radius: 12 }, { id: "fx2", effect: "blur" as const, radius: 4, bypass: true }, { id: "fx3", effect: "blur" as const, radius: 2, bypass: false }] };
    const [a, b] = toSequence({ frame_rate: "30", audio_rate: 48000, clips: [fx, clip("q", "video", 0, "1", "1")] }, { width: 1920, height: 1080 }, fps).clips;
    expect(a!.effects).toEqual([{ id: "fx1", effect: "blur", radius: 12 }, { id: "fx2", effect: "blur", radius: 4, bypass: true }, { id: "fx3", effect: "blur", radius: 2 }]);
    expect(b).not.toHaveProperty("effects");
  });
});

describe("transitions (group 17 contract preview)", () => {
  it("maps each transition op to its engine op, with sides as exact times", () => {
    const tr = { id: "tr1", transition: "dissolve" as const, from: "street", to: "interview-b", before: 6, after: 6 };
    expect(transitionOp({ type: "addTransition", transition: tr }, fps)).toEqual({ op: "add_transition", transition: "dissolve", from: "street", to: "interview-b", before: "1/5", after: "1/5", id: "tr1" });
    expect(transitionOp({ type: "updateTransition", id: "tr1", patch: { before: 9 } }, fps)).toEqual({ op: "update_transition", id: "tr1", before: "3/10" });
    expect(transitionOp({ type: "removeTransition", id: "tr1" }, fps)).toEqual({ op: "remove_transition", id: "tr1" });
  });

  it("reads the timeline's transitions in frames, and none when absent", () => {
    const tl = { frame_rate: "30", audio_rate: 48000, clips: [], transitions: [{ id: "tr1", transition: "dissolve" as const, from: "a", to: "b", before: "3/10", after: "4/15" }] };
    expect(toSequence(tl, { width: 1920, height: 1080 }, fps).transitions).toEqual([{ id: "tr1", transition: "dissolve", from: "a", to: "b", before: 9, after: 8 }]);
    expect(toSequence({ ...tl, transitions: [] }, { width: 1920, height: 1080 }, fps)).not.toHaveProperty("transitions");
  });
});

describe("keyframes (contract 0.31.0)", () => {
  // A clip from 1 s, so clip time (frames from its start) and sequence frames differ.
  const keyed: EngineClip = {
    ...clip("p", "video", 0, "1", "4"),
    transform: { scale: 0.5 },
    effects: [{ id: "fx1", effect: "blur", radius: 4 }],
    keyframes: [
      { property: "position", keys: [{ at: "0", value: { x: 10, y: -20 }, ease: "linear" }] },
      { property: "opacity", keys: [{ at: "1/2", value: 0.25, ease: "linear" }, { at: "2", value: 1, ease: "smooth" }] },
      { property: "effect", effect: "fx1", param: "radius", keys: [{ at: "-1", value: 8, ease: "ease_in" }] },
    ],
  };
  const radius = { property: "effect", effect: "fx1", param: "radius" } as const;

  it("reads each lane as a track in frames of clip time and the app's units, a key outside the clip kept", () => {
    expect(ctx([keyed]).seq.clips[0]!.keyframes).toEqual([
      { property: "position", keys: [{ at: 0, value: { x: 10, y: -20 }, ease: "linear" }] },
      { property: "opacity", keys: [{ at: 15, value: 25, ease: "linear" }, { at: 60, value: 100, ease: "smooth" }] },
      { property: "effect", effect: "fx1", param: "radius", keys: [{ at: -30, value: 8, ease: "ease_in" }] },
    ]);
  });

  it("maps key ops one to one, seconds on the clip and 0–1 for scale and opacity", () => {
    const c = ctx([keyed]);
    expect(toEngineOps({ type: "keyframe", clipId: "p", target: { property: "scale" }, at: 15, set: { value: 120, ease: "ease_out" } }, c)).toEqual([
      { op: "set_keyframe", clip: "p", property: "scale", at: "1/2", value: 1.2, ease: "ease_out" },
    ]);
    expect(toEngineOps({ type: "keyframe", clipId: "p", target: radius, at: -30, set: { value: 12 } }, c)).toEqual([
      { op: "set_keyframe", clip: "p", property: "effect", effect: "fx1", param: "radius", at: "-1", value: 12 },
    ]);
    expect(toEngineOps({ type: "keyframe", clipId: "p", target: { property: "opacity" }, at: 60, remove: true }, c)).toEqual([
      { op: "remove_keyframe", clip: "p", property: "opacity", at: "2" },
    ]);
    expect(toEngineOps({ type: "moveKeyframe", clipId: "p", target: { property: "position" }, from: 0, to: 6 }, c)).toEqual([
      { op: "move_keyframe", clip: "p", property: "position", from: "0", to: "1/5" },
    ]);
    expect(toEngineOps({ type: "clearKeyframes", clipId: "p", target: radius }, c)).toEqual([
      { op: "clear_keyframes", clip: "p", property: "effect", effect: "fx1", param: "radius" },
    ]);
  });

  it("tells the engine that a new key in a held stretch is held, and sends a value typed before a jump to its key", () => {
    const held = (ease: "hold" | "jump") => ctx([{ ...keyed, keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0, ease: "linear" }, { at: "2", value: 1, ease }] }] }]);
    const target = { property: "opacity" } as const;
    expect(held("hold").seq.clips[0]!.keyframes![0]!.keys[1]!.ease).toBe("hold");
    for (const ease of ["hold", "jump"] as const)
      expect(toEngineOps({ type: "keyframe", clipId: "p", target, at: 15, set: { value: 40 } }, held(ease))).toEqual([{ op: "set_keyframe", clip: "p", property: "opacity", at: "1/2", value: 0.4, ease }]);
    // On a key that is there the engine keeps the ease; one that is chosen goes as it is.
    expect(toEngineOps({ type: "keyframe", clipId: "p", target, at: 60, set: { value: 40 } }, held("hold"))).toEqual([{ op: "set_keyframe", clip: "p", property: "opacity", at: "2", value: 0.4 }]);
    expect(toEngineOps({ type: "keyframe", clipId: "p", target, at: 15, set: { value: 40, ease: "smooth" } }, held("hold"))).toMatchObject([{ ease: "smooth" }]);
    const typed = (ease: "hold" | "jump") => toEngineOps({ type: "value", clipIds: ["p"], target, value: 40, frame: 45 }, held(ease));
    expect(typed("hold")).toEqual([{ op: "set_keyframe", clip: "p", property: "opacity", at: "1/2", value: 0.4, ease: "hold" }]);
    expect(typed("jump")).toEqual([{ op: "set_keyframe", clip: "p", property: "opacity", at: "2", value: 0.4 }]);
  });

  it("counts a key of a clip that begins between two frames from its place in the film, as the engine does", () => {
    // 1/75 s and 76/75 s later: 77/75 s is before frame 31, so frame 31 is the first that has it, and frame 1 the clip's.
    const c = ctx([{ ...clip("p", "video", 0, "1/75", "4"), keyframes: [{ property: "opacity", keys: [{ at: "0", value: 1, ease: "linear" }, { at: "76/75", value: 0, ease: "hold" }] }] }]);
    const made = c.seq.clips[0]!;
    expect([made.start, ...made.keyframes![0]!.keys.map((k) => made.start + k.at)]).toEqual([1, 1, 31]);
    // And the key is found again by that frame.
    const target = { property: "opacity" } as const;
    expect(toEngineOps({ type: "keyframe", clipId: "p", target, at: 30, set: { value: 40 } }, c)).toEqual([{ op: "set_keyframe", clip: "p", property: "opacity", at: "76/75", value: 0.4 }]);
  });

  it("moves a caption by its exact times, and one that is set by hand to the frame", () => {
    const cues = [{ id: "a", start: "1012/1000", end: "139/100", text: "one" }, { id: "b", start: "139/100", end: "1701/1000", text: "two" }];
    const c = { ...ctx([]), cues };
    const go = (id: string) => toEngineOps({ type: "cueTime", cueId: id, start: 40, end: 50, by: 15 }, c);
    expect([go("a"), go("b")]).toEqual([[{ op: "update_cue", id: "a", start: "189/125", end: "189/100" }], [{ op: "update_cue", id: "b", start: "189/100", end: "2201/1000" }]]);
    expect(toEngineOps({ type: "cueTime", cueId: "a", end: 45 }, c)).toEqual([{ op: "update_cue", id: "a", end: "3/2" }]);
  });

  it("round-trips a key's time and value exactly: frame 10 at 30 fps is \"1/3\" and reads back as 10", () => {
    const [out] = toEngineOps({ type: "keyframe", clipId: "p", target: { property: "scale" }, at: 10, set: { value: 33.3 } }, ctx([keyed]));
    expect(out).toEqual({ op: "set_keyframe", clip: "p", property: "scale", at: "1/3", value: 0.333 });
    const { op: _o, clip: _c, ...key } = out as { op: string; clip: string; property: "scale"; at: string; value: number };
    const back = ctx([{ ...keyed, keyframes: [{ property: key.property, keys: [{ at: key.at, value: key.value, ease: "linear" }] }] }]);
    expect(back.seq.clips[0]!.keyframes).toEqual([{ property: "scale", keys: [{ at: 10, value: 33.3, ease: "linear" }] }]);
  });

  it("sends a Properties value as a key while the property has keys, else as its static value", () => {
    const c = ctx([keyed]);
    // Opacity is keyed: frame 45 of the sequence is 1/2 s into the clip, where a key already is.
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "opacity" }, value: 40, frame: 45 }, c)).toEqual([
      { op: "set_keyframe", clip: "p", property: "opacity", at: "1/2", value: 0.4 },
    ]);
    // Position is keyed: one axis changes, the other keeps its value there.
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "position" }, axis: "y", value: 5, frame: 30 }, c)).toEqual([
      { op: "set_keyframe", clip: "p", property: "position", at: "0", value: { x: 10, y: 5 } },
    ]);
    // Scale and rotation have no keys: set_transform with that field alone.
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "scale" }, value: 80, frame: 45 }, c)).toEqual([{ op: "set_transform", clip: "p", scale: 0.8 }]);
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "rotation" }, value: -15, frame: 45 }, c)).toEqual([{ op: "set_transform", clip: "p", rotation: -15 }]);
    // The same value sends nothing: the engine refuses an op that changes nothing.
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "scale" }, value: 50, frame: 45 }, c)).toEqual([]);
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "opacity" }, value: 25, frame: 45 }, c)).toEqual([]);
  });

  it("sends an unkeyed radius as update_effect, and refuses keys on sound and text", () => {
    const { keyframes: _k, ...bare } = keyed;
    const plain = ctx([bare]);
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: radius, value: 9, frame: 45 }, plain)).toEqual([{ op: "update_effect", clip: "p", id: "fx1", radius: 9 }]);
    expect(toEngineOps({ type: "value", clipIds: ["p"], target: { property: "position" }, axis: "x", value: 7, frame: 45 }, plain)).toEqual([{ op: "set_transform", clip: "p", x: 7, y: 0 }]);
    expect(() => toEngineOps({ type: "value", clipIds: ["p"], target: { property: "size" }, value: 40, frame: 45 }, plain)).toThrow("The engine has no keys for sound or text yet.");
  });

  it("resets Transform as one edit: defaults for the fields that differ, and each keyed transform lane cleared", () => {
    const moved = ctx([{ ...keyed, transform: { x: 40, scale: 0.5, rotation: 0 } }]);
    // Position and opacity are keyed; the radius lane is the blur's, not Transform's, and stays.
    expect(toEngineOps({ type: "reset", clipIds: ["p"], section: "transform" }, moved)).toEqual([
      { op: "set_transform", clip: "p", x: 0, scale: 1 },
      { op: "clear_keyframes", clip: "p", property: "position" },
      { op: "clear_keyframes", clip: "p", property: "opacity" },
    ]);
    const { keyframes: _k, effects: _e, transform: _t, ...plain } = keyed;
    expect(toEngineOps({ type: "reset", clipIds: ["p"], section: "transform" }, ctx([{ ...plain, transform: { opacity: 0.4 } }]))).toEqual([{ op: "set_transform", clip: "p", opacity: 1 }]);
    expect(toEngineOps({ type: "reset", clipIds: ["p"], section: "transform" }, ctx([plain]))).toEqual([]);
    expect(() => toEngineOps({ type: "reset", clipIds: ["p"], section: "sound" }, ctx([plain]))).toThrow("The engine has no per-clip sound or text settings yet.");
  });

  it("no longer refuses effects, transitions, keys or captions", () => {
    for (const k of ["addEffect", "updateEffect", "removeEffect", "addTransition", "updateTransition", "removeTransition", "value", "keyframe", "moveKeyframe", "clearKeyframes", "reset", "setCaptions", "cueText", "cueTime", "removeCue", "captionStyle", "captionTrack"] as const) {
      expect(UNSUPPORTED_EDITS[k]).toBeUndefined();
    }
  });

  it("stores hide and lock in an engine that keeps them, and holds a track's itself for an older one", () => {
    const timeline = { frame_rate: "30", audio_rate: 48000, clips: [], audio_tracks: [{ track: 0, role: "audio" as const, muted: false, solo: false, locked: true }], video_tracks: [{ track: 1, hidden: true }] };
    const seq = { ...toSequence(timeline, { width: 1920, height: 1080 }, parseTime("30")), layers: [{ id: "a", kind: "text" as const, start: 0, end: 9, x: 0, y: 0, opacity: 100, hidden: true }, { id: "b", kind: "text" as const, start: 0, end: 9, x: 0, y: 0, opacity: 100 }] };
    expect(seq.tracks.map((t) => [t.id, t.hidden, t.locked])).toEqual([["V2", true, false], ["V1", false, false], ["A1", false, true]]);
    expect(withLocalTracks(seq, undefined, undefined, true).tracks).toMatchObject([{ hidden: true }, { hidden: false }, { locked: true }]);
    const c = { seq, clips: new Map(), media: new Map(), fps: parseTime("30") };
    const ops = (op: EditOp, keepsState = true) => toEngineOps(op, { ...c, keepsState });
    expect(ops({ type: "track", trackId: "V2", patch: { hidden: false, locked: true } })).toEqual([{ op: "set_track", stream: "video", track: 1, hidden: false, locked: true }]);
    expect(ops({ type: "track", trackId: "A1", patch: { locked: false } })).toEqual([{ op: "set_track", track: 0, locked: false }]);
    expect(ops({ type: "layerState", ids: ["a", "b"], patch: { hidden: true } })).toEqual([{ op: "set_layer", layer: "b", hidden: true }]);
    expect(ops({ type: "track", trackId: "V1", patch: { hidden: true } }, false)).toEqual([]);
    expect(() => ops({ type: "layerState", ids: ["a"], patch: { hidden: false } }, false)).toThrow("can’t hide or lock text and graphics yet");
  });
});

describe("several track moves in one edit", () => {
  const move = (from: number, to: number, stream: "video" | "audio" = "audio") => ({ op: "move_track", stream, from, to }) as const;
  it("say where each track ends up after all of them", () => {
    expect(trackMovesIn([])).toBeUndefined();
    expect(trackMovesIn([move(0, 2)])).toEqual(movePermutation("audio", 0, 2));
    // A1 to the bottom of three, then what is now on top there too: A3 has gone up twice.
    expect(trackMovesIn([move(0, 2), move(0, 2)])).toEqual(new Map([["A1", "A2"], ["A2", "A3"], ["A3", "A1"]]));
    expect(trackMovesIn([move(0, 1), move(0, 1, "video")])).toEqual(new Map([["A1", "A2"], ["A2", "A1"], ["V1", "V2"], ["V2", "V1"]]));
  });
});

describe("a sound whose level follows keys (0.50.0)", () => {
  it("has them with its levels, and not among the picture's keyframes", () => {
    const c = { id: "s", media: "a".repeat(64), stream: "audio" as const, track: 0, start: "0", source_in: "0", duration: "4", gain_db: -6, keyframes: [{ property: "gain" as const, keys: [{ at: "1/2", value: -12, ease: "linear" as const }, { at: "3", value: 0, ease: "smooth" as const }] }] };
    const [clip] = toSequence({ frame_rate: "30", audio_rate: 48000, clips: [c] }, { width: 1920, height: 1080 }, fps).clips;
    expect(clip!.levels).toMatchObject({ gainDb: -6, keys: [{ at: 0.5, db: -12, ease: "linear" }, { at: 3, db: 0, ease: "smooth" }] });
    expect(clip).not.toHaveProperty("keyframes");
  });
});

describe("a video with transparency (0.50.0)", () => {
  it("shows what is under it only in a clip the engine draws that way", () => {
    const c = { id: "new", media: "a".repeat(64), stream: "video" as const, track: 1, start: "0", source_in: "0", duration: "2" };
    const clips = toSequence({ frame_rate: "30", audio_rate: 48000, clips: [{ ...c, clear: true }, { ...c, id: "old", start: "2" }] }, { width: 1920, height: 1080 }, fps).clips;
    expect(clips.map((x) => [x.id, x.clear, x.seeThrough])).toEqual([["new", true, true], ["old", undefined, undefined]]);
  });
});

describe("an image (0.48.0)", () => {
  const logo: EngineMedia = { hash: "b".repeat(64), name: "logo.png", path: "media/logo.png", bytes: 9, video: { width: 400, height: 200, frame_rate: "1", frames: 1, start: "0", end: "1", codec: "png", still: { clear: true, turned: 1 } } };

  it("is media without a length of its own: a new clip of it is five seconds", () => {
    const of = (m: EngineMedia) => toMediaAsset(m, fps, { root: "/w", addedAt: 0, present: true });
    expect(of(logo)).toMatchObject({ kind: "image", duration: 150, width: 400, height: 200, hasAudio: false, clear: true });
    expect(of({ ...logo, video: { ...logo.video!, still: { clear: false, turned: 6 } } })).not.toHaveProperty("clear");
  });

  it("is a clip that says so", () => {
    const tl = { frame_rate: "30", audio_rate: 48000, clips: [{ id: "l", media: logo.hash, stream: "video" as const, track: 1, start: "2", source_in: "0", duration: "60", framing: "fit" as const, still: true }] };
    expect(toSequence(tl, { width: 1920, height: 1080 }, fps).clips[0]).toMatchObject({ start: 60, duration: 1800, sourceIn: 0, still: true, framing: "fit" });
    const drawnOut = { ...tl, clips: [{ ...tl.clips[0]!, source_in: "-2" }] };
    expect(toSequence(drawnOut, { width: 1920, height: 1080 }, fps).clips[0]).toMatchObject({ start: 60, duration: 1800, sourceIn: 0, still: true });
  });
});

describe("links the engine keeps (0.50.0)", () => {
  const linked = (c: EngineClip, link: string): EngineClip => ({ ...c, link });
  const pair = (link?: string, sound = "0") => [clip("v", "video", 0, "0", "2"), clip("s", "audio", 0, sound, "2")].map((c) => (link ? linked(c, link) : c));
  const ops = (op: EditOp, clips: EngineClip[], more: Partial<EditContext> = {}) => toEngineOps(op, { ...ctx(clips), keepsLinks: true, ...more });

  it("go before what names and places say, and one alone is a clip separated on purpose", () => {
    const links = deriveLinks([linked(clip("a", "video", 0, "0", "1"), "l1"), linked(clip("b", "audio", 0, "5", "1"), "l1"), linked(clip("x", "video", 1, "0", "1"), "x"), linked(clip("x-sound", "audio", 1, "0", "1"), "x-sound")]);
    expect([links.get("a"), links.get("b"), links.has("x"), links.has("x-sound")]).toEqual(["linked-l1", "linked-l1", false, false]);
    // Neither has one: as in every older project.
    expect(deriveLinks([clip("x", "video", 1, "0", "1"), clip("x-sound", "audio", 1, "0", "1")]).get("x")).toBe("link-x");
    // Only one of them was ever linked: no pair to work out.
    expect(deriveLinks([linked(clip("x", "video", 1, "0", "1"), "x"), clip("x-sound", "audio", 1, "0", "1")]).size).toBe(0);
  });

  it("separates and links, as one step each", () => {
    expect(ops({ type: "link", clipIds: ["v", "s"], linked: false }, pair("l1"))).toEqual([{ op: "link_clips", clips: ["v", "s"], linked: false }]);
    expect(ops({ type: "link", clipIds: ["v", "s"], linked: true }, pair("l1"))).toEqual([{ op: "link_clips", clips: ["v", "s"] }]);
    expect(() => toEngineOps({ type: "link", clipIds: ["v", "s"], linked: true }, ctx(pair()))).toThrow("too old");
  });

  it("does what the app says to both, and alone what it says to one", () => {
    const move = (clipIds: string[]): EditOp => ({ type: "move", clipIds, delta: 30 });
    expect(ops(move(["v", "s"]), pair("l1"))).toEqual([{ op: "move_clip", id: "v", delta_frames: 30 }, { op: "move_clip", id: "s", delta_frames: 30 }]);
    expect(ops(move(["v"]), pair("l1"))).toEqual([{ op: "move_clip", id: "v", delta_frames: 30, alone: true }]);
    expect(ops({ type: "delete", clipIds: ["s"] }, pair("l1"))).toEqual([{ op: "remove_clip", id: "s", alone: true }]);
    // The other edge of the other clip is another thing.
    const trims: EditOp = { type: "batch", ops: [{ type: "trim", clipId: "v", edge: "start", delta: 3 }, { type: "trim", clipId: "s", edge: "end", delta: -3 }] };
    expect(ops(trims, pair("l1")).map((o) => (o as { alone?: true }).alone)).toEqual([true, true]);
    // One that is linked to nothing needs no word.
    expect(ops(move(["v"]), pair("l1").slice(0, 1))).toEqual([{ op: "move_clip", id: "v", delta_frames: 30 }]);
  });

  it("changes one of a pair where the app means one: Alt on an edge, Alt+click and Delete, a track that goes", () => {
    // As useClipDrag sends an edge dragged with Alt.
    const edge: EditOp = { type: "batch", ops: [{ type: "trim", clipId: "s", edge: "end", delta: -5 }] };
    expect(ops(edge, pair("l1"))).toEqual([{ op: "trim_clip", id: "s", edge: "end", delta_frames: -5, alone: true }]);
    expect(ops({ type: "delete", clipIds: ["v"] }, pair("l1"))).toEqual([{ op: "remove_clip", id: "v", alone: true }]);
    // Only to another track: its partner stays where it is.
    const up = [...pair("l1"), clip("w", "video", 1, "5", "1")];
    expect(ops({ type: "move", clipIds: ["v", "s"], delta: 0, tracks: { v: "V2" } }, up)).toEqual([{ op: "move_clip", id: "v", track: 1, alone: true }]);
    // The upper track goes with what is on it; the sounds of its clips are on another one, and stay.
    const upper = [clip("w", "video", 0, "0", "1"), linked(clip("v", "video", 1, "0", "2"), "l1"), linked(clip("v2", "video", 1, "4", "1"), "l2"), linked(clip("s", "audio", 0, "0", "2"), "l1"), linked(clip("s2", "audio", 0, "4", "1"), "l2")];
    expect(ops({ type: "removeTrack", trackId: "V2" }, upper)).toEqual([{ op: "remove_clip", id: "v", alone: true }, { op: "remove_clip", id: "v2", alone: true }]);
    // A pair only its names tell of: the engine takes nothing along.
    expect(ops({ type: "delete", clipIds: ["v"] }, pair())).toEqual([{ op: "remove_clip", id: "v" }]);
  });

  it("means some of several linked clips, not the rest", () => {
    const three = [...pair("l1"), linked(clip("mic", "audio", 1, "0", "2"), "l1")];
    expect(ops({ type: "move", clipIds: ["v", "s"], delta: 3 }, three).map((o) => (o as { alone?: true }).alone)).toEqual([true, true]);
    expect(ops({ type: "move", clipIds: ["v", "s", "mic"], delta: 3 }, three).some((o) => "alone" in o)).toBe(false);
  });

  it("splits both at one moment, and leaves a partner that isn't under the cut to the engine", () => {
    const split = (clips: EngineClip[]) => ops({ type: "split", clipIds: ["v"], at: 30 }, clips);
    expect(split(pair("l1")).map((o) => o.op)).toEqual(["split_clip", "split_clip"]);
    expect(split(pair("l1", "4"))).toEqual([{ op: "split_clip", id: "v", frame: 30, new_id: "v-30" }]);
    // Under the cut, and its track is locked: it stays whole, as the app says it does.
    const held = (clips: EngineClip[]) => {
      const { seq } = ctx(clips);
      return ops({ type: "split", clipIds: ["v"], at: 30 }, clips, { seq: { ...seq, tracks: seq.tracks.map((t) => (t.id === "A1" ? { ...t, locked: true } : t)) } });
    };
    expect(held(pair("l1"))).toEqual([{ op: "split_clip", id: "v", frame: 30, new_id: "v-30", alone: true }]);
    expect(held(pair("l1", "4"))).toEqual([{ op: "split_clip", id: "v", frame: 30, new_id: "v-30" }]);
    // The engine knows nothing of this pair.
    expect(held(pair())).toEqual([{ op: "split_clip", id: "v", frame: 30, new_id: "v-30" }]);
  });

  it("puts a pair of an older project down as one with its first edit, once", () => {
    const both: EditOp = { type: "move", clipIds: ["v", "s"], delta: 30 };
    expect(ops(both, pair())).toEqual([{ op: "link_clips", clips: ["v", "s"] }, { op: "move_clip", id: "v", delta_frames: 30 }, { op: "move_clip", id: "s", delta_frames: 30 }]);
    expect(ops({ type: "move", clipIds: ["v"], delta: 30 }, pair())).toEqual([{ op: "link_clips", clips: ["v", "s"] }, { op: "move_clip", id: "v", delta_frames: 30, alone: true }]);
    // Both go: nothing to say. Separated: that is what is said.
    expect(ops({ type: "delete", clipIds: ["v", "s"] }, pair())).toEqual([{ op: "remove_clip", id: "v" }, { op: "remove_clip", id: "s" }]);
    expect(ops({ type: "link", clipIds: ["v", "s"], linked: false }, pair())).toHaveLength(1);
    // An older engine is told nothing of it.
    expect(toEngineOps(both, ctx(pair()))).toHaveLength(2);
  });

  it("leaves a pair with a locked track as it was, and moves what isn't locked by itself", () => {
    const c = ctx(pair());
    const seq = { ...c.seq, tracks: c.seq.tracks.map((t) => (t.id === "A1" ? { ...t, locked: true } : t)) };
    expect(ops({ type: "move", clipIds: ["v"], delta: 30 }, pair(), { seq })).toEqual([{ op: "move_clip", id: "v", delta_frames: 30 }]);
  });

  it("sends a speed as an exact fraction, with what the sound needs, and a held frame", () => {
    // 60 frames of the file.
    const speed = (duration: number, more: Partial<Extract<EditOp, { type: "speed" }>> = {}): EditOp => ({ type: "speed", clipId: "v", duration, backwards: false, push: true, ...more });
    const ops = (op: EditOp, clips: EngineClip[]) => toEngineOps(op, { ...ctx(clips), keepsLinks: true, setsSpeed: true });
    const set = (op: EditOp, clips = pair("l1")) => ops(op, clips).find((o) => o.op === "set_speed");
    expect(ops(speed(30), pair("l1"))).toEqual([{ op: "set_speed", clip: "v", speed: "2", push: true, pitch: "follow" }]);
    expect(set(speed(80, { push: false }))).toEqual({ op: "set_speed", clip: "v", speed: "3/4", pitch: "follow" });
    expect(set(speed(60, { backwards: true }))).toMatchObject({ speed: "-1" });
    expect(set(speed(30), pair("l1").slice(0, 1))).toEqual({ op: "set_speed", clip: "v", speed: "2", push: true });
    // From the speed it has: of the file, not of what it lasts now.
    const quick = pair("l1").map((c) => ({ ...c, duration: "1", speed: "-2" }));
    expect(set(speed(60), quick)).toMatchObject({ speed: "1" });
    expect(ops(speed(30, { backwards: true }), quick)).toEqual([]);
    // A sound's odd length: near enough, in numbers the engine takes.
    const odd = [{ ...clip("s", "audio", 0, "0", "2"), duration: "1234567/440003" }];
    const [n, d] = (set({ ...speed(50), clipId: "s" } as EditOp, odd) as { speed: string }).speed.split("/").map(Number) as [number, number];
    expect(Math.max(n, d)).toBeLessThanOrEqual(1_000_000);
    expect(n / d).toBeCloseTo(1234567 / 440003 / (50 / 30), 3);
    // A pair only its names tell of is put down as one first.
    expect(ops({ type: "hold", clipId: "v", at: 15, duration: 45 }, pair())).toEqual([{ op: "link_clips", clips: ["v", "s"] }, { op: "set_speed", clip: "v", speed: "0", at: "1/2", duration: "3/2", sound: "pause", push: true }]);
    expect(n / d).toBeCloseTo(1234567 / 440003 / (50 / 30), 6);
    // Turned round it takes the time it takes, though that is no whole number of frames.
    const off = pair("l1").map((c) => ({ ...c, duration: "50/27", speed: "27/25" }));
    expect(set(speed(56, { backwards: true }), off)).toMatchObject({ speed: "-27/25" });
    // An engine of 0.50.0 keeps links and has no set_speed.
    expect(() => toEngineOps(speed(30), { ...ctx(pair()), keepsLinks: true })).toThrow("too old");
  });

  it("reads a clip's ramps in frames, and sends one speed only where it has one (0.61.0)", () => {
    const op = (duration: number): EditOp => ({ type: "speed", clipId: "v", duration, backwards: false, push: true });
    const send = (duration: number, c: EngineClip) => toEngineOps(op(duration), { ...ctx([c]), keepsLinks: true, setsSpeed: true });
    const run: EngineClip = { ...clip("v", "video", 0, "0", "33/4", "1/90"), ramps: [{ at: "3", duration: "1", to: "1/4", from: "3" }, { at: "6", duration: "1", to: "1", from: "33/8" }] };
    const read = ctx([run]).seq.clips[0]!;
    expect(read.ramps).toEqual([{ at: 90, duration: 30, to: 0.25, from: 90 }, { at: 180, duration: 30, to: 1, from: 123.75 }]);
    expect(read).not.toHaveProperty("speed");
    // A part of a frame in the file is kept, as with a speed.
    expect(read.sourceIn).toBeCloseTo(1 / 3, 9);
    expect(() => send(60, run)).toThrow(/ask the chat/i);
    // Cut out between the two: it goes at a quarter all through, and `speed` is only what it was before the first.
    const slow = (more: Partial<EngineClip> = {}): EngineClip => ({ ...run, source_in: "29/8", duration: "2", ramps: [{ at: "-1", duration: "1", to: "1/4", from: "3" }, { at: "2", duration: "1", to: "1", from: "33/8" }], ...more });
    expect(send(30, slow())).toEqual([{ op: "set_speed", clip: "v", speed: "1/2", push: true }]);
    expect(send(60, slow())).toEqual([]);
    expect(() => send(30, slow({ duration: "61/30" }))).toThrow(/ask the chat/i);
    // None is as it always was.
    expect(ctx([{ ...run, ramps: [] }]).seq.clips[0]).not.toHaveProperty("ramps");
  });

  it("sends a part of the film as the engine's groups, and never takes clips along with a text", () => {
    const M1 = pair("l1").map((c) => ({ ...c, group: "fight" }));
    const c = { ...ctx(M1), groupsClips: true };
    expect(c.seq.clips.map((x) => x.group)).toEqual(["fight", "fight"]);
    const op = (o: EditOp) => toEngineOps(o, c);
    expect(op({ type: "group", path: "fight", clipIds: ["v", "s"], cueIds: ["c1"] })).toEqual([{ op: "group_range", group: "fight", clips: ["v", "s"], cues: ["c1"] }]);
    expect(op({ type: "group", path: null, layerIds: ["t"] })).toEqual([{ op: "group_range", group: null, layers: ["t"] }]);
    expect(op({ type: "renameGroup", path: "fight", to: null })).toEqual([{ op: "rename_group", group: "fight", to: null }]);
    const hidden = { ...c, seq: { ...c.seq, layerGroups: [{ path: "fight", hidden: true as const }] } };
    expect(toEngineOps({ type: "renameGroup", path: "fight", to: null }, hidden)).toEqual([{ op: "set_group", group: "fight", hidden: false }, { op: "rename_group", group: "fight", to: null }]);
    expect(toEngineOps({ type: "renameGroup", path: "fight", to: "last" }, hidden)).toEqual([{ op: "rename_group", group: "fight", to: "last" }]);
    expect(op({ type: "moveGroup", path: "fight", delta: -12 })).toEqual([{ op: "move_group", group: "fight", delta_frames: -12 }]);
    expect(op({ type: "groupState", path: "fight", patch: { hidden: true } })).toEqual([{ op: "set_group", group: "fight", hidden: true }]);
    expect(op({ type: "removeGroup", path: "fight" })).toEqual([{ op: "remove_group", group: "fight" }]);
    // The title of the part, by the part's name: the clips in it stay, and keep their length.
    const layer = { id: "t", kind: "text", words: "FIGHT", start: 0, end: 90, x: 0, y: 0, opacity: 100, group: "fight" } as const;
    const withTitle = { ...c, seq: { ...c.seq, layers: [layer] }, state: { layers: [{ id: "t", kind: "text", text: "FIGHT", start: "0", duration: "3" }] } };
    expect(toEngineOps({ type: "removeLayers", ids: ["t"], group: "fight" }, withTitle)).toEqual([{ op: "remove_layer", id: "t" }]);
    expect(toEngineOps({ type: "layers", ids: ["t"], group: "fight", act: { do: "trim", edge: "end", by: 15 } }, withTitle).some((o) => o.op === "trim_group")).toBe(false);
    expect(toEngineOps({ type: "layerState", ids: [], groups: ["fight"], patch: { hidden: true } }, { ...withTitle, keepsState: true })).toEqual([{ op: "set_layer", layer: "t", hidden: true }]);
    expect(() => toEngineOps({ type: "group", path: "x", clipIds: ["v"] }, ctx(M1))).toThrow("too old");
  });

  it("names a key between two frames by the engine's own time, and keeps where such a clip begins in its file", () => {
    const at = { property: "opacity" as const };
    const quick = { ...clip("v", "video", 0, "0", "1"), speed: "2", source_in: "1/60", keyframes: [{ property: "opacity" as const, keys: [{ at: "1/4", value: 1, ease: "linear" as const }, { at: "1/2", value: 0.5, ease: "linear" as const }] }] };
    const c = ctx([quick]);
    // 7.5 frames in: shown at 8.
    expect(c.seq.clips[0]!.keyframes![0]!.keys.map((k) => k.at)).toEqual([8, 15]);
    expect(c.seq.clips[0]!.sourceIn).toBe(0.5);
    const op = (o: EditOp) => toEngineOps(o, c);
    expect(op({ type: "keyframe", clipId: "v", target: at, at: 8, remove: true })).toEqual([{ op: "remove_keyframe", clip: "v", property: "opacity", at: "1/4" }]);
    expect(op({ type: "keyframe", clipId: "v", target: at, at: 8, set: { value: 40 } })).toMatchObject([{ op: "set_keyframe", at: "1/4" }]);
    expect(op({ type: "moveKeyframe", clipId: "v", target: at, from: 8, to: 10 })).toMatchObject([{ from: "1/4", to: "1/3" }]);
    expect(op({ type: "value", clipIds: ["v"], target: at, value: 30, frame: 8 })).toMatchObject([{ op: "set_keyframe", at: "1/4" }]);
    // A new one is on its frame.
    expect(op({ type: "keyframe", clipId: "v", target: at, at: 3, set: { value: 40 } })).toMatchObject([{ at: "1/10" }]);
  });

  it("links a picture put in with its sound from the start", () => {
    const base = { assetId: M, start: 30, sourceIn: 0, duration: 45, linkId: "l-1" };
    const out = ops({ type: "batch", ops: [{ type: "insert", id: "c", clip: { ...base, trackId: "V1" } }, { type: "insert", id: "d", clip: { ...base, trackId: "A1" } }] }, []);
    expect(out.map((o) => o.op)).toEqual(["add_clip", "add_clip", "link_clips"]);
    expect(out[2]).toEqual({ op: "link_clips", clips: ["c", "c-sound"] });
  });

  it("gives an empty film their size and rates first, and counts in those", () => {
    const out = ops({ type: "importScenes", at: 0, format: { width: 1280, height: 720, rate: "24", audioRate: 48000 }, scenes: [{ id: "one", clipId: "c-one", name: "One", file: "/one.toma", duration: 48, sound: false }] }, []);
    expect(out).toEqual([
      { op: "set_canvas", width: 1280, height: 720 },
      { op: "set_timeline_rates", frame_rate: "24" },
      { op: "set_sequence", id: "one", name: "One", file: "/one.toma" },
      { op: "add_clip", id: "c-one", media: "sequence:one", stream: "video", track: 0, start: "0", source_in: "0", duration: "2" },
    ]);
  });

  it("brings several projects in with room made once, each behind the one before it", () => {
    const from = (id: string, duration: number, sound: boolean) => ({ id, clipId: `c-${id}`, name: id, file: `/parts/${id}.toma`, duration, sound });
    const out = ops({ type: "importScenes", at: 30, scenes: [{ ...from("one", 45, true), gainDb: -3 }, from("two", 60, false)] }, [clip("v", "video", 0, "0", "1"), clip("w", "video", 0, "1", "1")]);
    expect(out).toEqual([
      { op: "shift_from", at: "1", by: "7/2" },
      { op: "set_sequence", id: "one", name: "one", file: "/parts/one.toma" },
      { op: "add_clip", id: "c-one", media: "sequence:one", stream: "video", track: 0, start: "1", source_in: "0", duration: "3/2", sound: true },
      { op: "set_clip_gain", clip: "c-one-sound", gain_db: -3 },
      { op: "set_sequence", id: "two", name: "two", file: "/parts/two.toma" },
      { op: "add_clip", id: "c-two", media: "sequence:two", stream: "video", track: 0, start: "5/2", source_in: "0", duration: "2" },
    ]);
  });
});
