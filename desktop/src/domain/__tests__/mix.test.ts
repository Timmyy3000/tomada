import { clipDbAt, levelAt, masterAmp, MAX_VOICES, mixAt } from "../mix";
import type { Clip, MediaAsset, Sequence, Track, TrackRole } from "../types";

// 10 frames and 10 samples a second: frame n is sample n, so every edge is easy to count.
const RATE = 10;
const at = (n: number) => (n + 0.5) / RATE;

const track = (id: string, role: TrackRole, extra: Partial<Track> = {}): Track => ({
  id,
  ref: id,
  role,
  initialRole: role,
  hidden: false,
  muted: false,
  locked: false,
  soloed: false,
  color: null,
  ...extra,
});
const sound = (id: string, trackId: string, start: number, duration: number, levels?: Clip["levels"]): Clip => ({
  id,
  trackId,
  assetId: "m",
  start,
  sourceIn: 0,
  duration,
  ...(levels ? { levels } : {}),
});
const seqOf = (tracks: Track[], clips: Clip[]): Sequence => ({ fps: 10, frame: { width: 1920, height: 1080, backdrop: "#000000" }, tracks, clips });
const flat = { gains: [], fadeIn: 0, fadeOut: 0, gainDb: 0 };
const amp = (db: number) => 10 ** (db / 20);

describe("preview mix levels, as the engine mixes (docs/audio.md)", () => {
  it("fades in and out in n + 1 equal steps of amplitude, never silencing a sample", () => {
    const c = sound("a", "A1", 0, 20, { ...flat, fadeIn: 0.4, fadeOut: 0.3 });
    const s = seqOf([track("A1", "audio")], [c]);
    expect([0, 1, 2, 3, 4].map((n) => levelAt(s, c, at(n), RATE))).toEqual([1 / 5, 2 / 5, 3 / 5, 4 / 5, 1]);
    // Last sample is 19: the fade out of 3 samples ends 1/4 of the way up.
    expect([16, 17, 18, 19].map((n) => levelAt(s, c, at(n), RATE))).toEqual([1, 3 / 4, 2 / 4, 1 / 4]);
    expect(levelAt(s, c, at(20), RATE)).toBe(0);
  });

  it("multiplies in the track's level per clip; the master level is one factor on the sum (0.18)", () => {
    const c = sound("a", "A1", 0, 10, { ...flat, gainDb: -6 });
    const s = { ...seqOf([track("A1", "audio", { gainDb: -9 })], [c]), masterGainDb: -3 };
    expect(levelAt(s, c, at(5), RATE)).toBeCloseTo(amp(-6) * amp(-9), 12);
    expect(masterAmp(s)).toBeCloseTo(amp(-3), 12);
    expect(masterAmp(seqOf([], []))).toBe(1);
  });

  it("ramps a level change inside its interval, and multiplies it with a fade and the clip gain", () => {
    const half = 20 * Math.log10(0.5);
    const c = sound("a", "A1", 0, 30, { gains: [{ offset: 1, duration: 1, gainDb: half, ramp: 0.2 }], fadeIn: 1.2, fadeOut: 0, gainDb: 6 });
    const s = seqOf([track("A1", "audio")], [c]);
    const g = amp(6);
    // Samples 10..19 are inside; a 2-sample ramp moves a third of the way per sample.
    expect(levelAt(s, c, at(10), RATE)).toBeCloseTo((11 / 13) * (1 - 0.5 / 3) * g, 12);
    expect(levelAt(s, c, at(11), RATE)).toBeCloseTo((12 / 13) * (1 - 0.5 * (2 / 3)) * g, 12);
    expect(levelAt(s, c, at(15), RATE)).toBeCloseTo(0.5 * g, 12);
    expect(levelAt(s, c, at(19), RATE)).toBeCloseTo((1 - 0.5 / 3) * g, 12);
    expect(levelAt(s, c, at(20), RATE)).toBeCloseTo(g, 12);
  });

  it("takes the clip's level from its keys, in dB, and not from its gain while there are any", () => {
    const keys = [{ at: 1, db: -20, ease: "linear" as const }, { at: 2, db: 0, ease: "linear" as const }, { at: 3, db: -40, ease: "ease_in" as const }];
    const c = sound("a", "A1", 5, 40, { ...flat, gainDb: 12, keys });
    const s = seqOf([track("A1", "audio", { gainDb: -3 })], [c]);
    const level = (sec: number) => 20 * Math.log10(levelAt(s, c, at(5 + sec * RATE), RATE)) + 3;
    // Held before the first and after the last; a quarter of the way in time with ease_in is a sixteenth in dB.
    expect([0, 1, 1.5, 2, 2.5, 3, 3.9].map((t) => +level(t).toFixed(9))).toEqual([-20, -20, -10, 0, -10, -40, -40]);
  });

  it("keeps an ease that runs past its key within -120 and 24 dB, and reads keys outside the clip", () => {
    const keys = [{ at: -1, db: -20, ease: "linear" as const }, { at: 3, db: 24, ease: "back" as const }];
    const lv = { ...flat, keys };
    expect(Math.max(...Array.from({ length: 41 }, (_, i) => clipDbAt(lv, -1 + i / 10)))).toBe(24);
    expect(clipDbAt({ ...flat, keys: [keys[0]!, { ...keys[1]!, ease: "linear" }] }, 0)).toBe(-9);
  });

  it("ducks a track over the attack before a voice clip and the recovery after it", () => {
    const music = sound("m", "A2", 0, 50, flat);
    const s = seqOf(
      [track("A1", "dialogue"), track("A2", "music", { duck: { by: ["dialogue"], depthDb: -12, attack: 0.2, recovery: 0.3 } })],
      [sound("v", "A1", 10, 10, flat), music],
    );
    const down = (w: number) => 1 + (amp(-12) - 1) * w;
    const got = [7, 8, 9, 10, 19, 20, 21, 22, 23].map((n) => levelAt(s, music, at(n), RATE));
    const want = [1, down(1 / 3), down(2 / 3), down(1), down(1), down(3 / 4), down(2 / 4), down(1 / 4), 1];
    got.forEach((v, i) => expect(v).toBeCloseTo(want[i]!, 12));
  });

  it("takes the deepest duck where two voice clips reach a sample, and ignores the voice's own level", () => {
    const music = sound("m", "A2", 0, 50, flat);
    const quiet = { ...flat, gainDb: -120 };
    const s = seqOf(
      [track("A1", "dialogue"), track("A2", "music", { duck: { by: ["dialogue"], depthDb: -12, attack: 0, recovery: 0.4 } })],
      [sound("v1", "A1", 10, 5, quiet), sound("v2", "A1", 17, 5, flat), music],
    );
    const down = (w: number) => 1 + (amp(-12) - 1) * w;
    // Sample 16: recovering from v1 (weight 3/5); v2 has no attack, so it doesn't reach yet.
    expect(levelAt(s, music, at(16), RATE)).toBeCloseTo(down(3 / 5), 12);
    expect(levelAt(s, music, at(17), RATE)).toBeCloseTo(down(1), 12);
  });

  it("hears nothing on a muted track or an unsoloed one, and a muted voice stops ducking", () => {
    const music = sound("m", "A2", 0, 50, flat);
    const voice = sound("v", "A1", 0, 50, flat);
    const duck = { by: ["dialogue" as const], depthDb: -12, attack: 0, recovery: 0 };
    const muted = seqOf([track("A1", "dialogue", { muted: true }), track("A2", "music", { duck })], [voice, music]);
    expect(levelAt(muted, voice, at(5), RATE)).toBe(0);
    expect(levelAt(muted, music, at(5), RATE)).toBe(1);
    const solo = seqOf([track("A1", "dialogue", { soloed: true }), track("A2", "music", { duck })], [voice, music]);
    expect(levelAt(solo, music, at(5), RATE)).toBe(0);
    expect(levelAt(solo, voice, at(5), RATE)).toBe(1);
  });

  it("plays dialogue, music and effects together under a picture cutaway", () => {
    const media: MediaAsset[] = [
      { id: "th", name: "talking-head.mp4", kind: "video", hasAudio: true } as MediaAsset,
      { id: "broll", name: "broll.mp4", kind: "video", hasAudio: false } as MediaAsset,
      { id: "mus", name: "music.wav", kind: "audio", hasAudio: true } as MediaAsset,
      { id: "sfx", name: "whoosh.wav", kind: "audio", hasAudio: true } as MediaAsset,
    ];
    const s = seqOf(
      [track("V2", "broll"), track("V1", "video"), track("A1", "dialogue"), track("A2", "music", { duck: { by: ["dialogue"], depthDb: -12, attack: 0, recovery: 0 } }), track("A3", "effects")],
      [
        { ...sound("cut", "V2", 0, 40), assetId: "broll" },
        { ...sound("pic", "V1", 0, 40), assetId: "th" },
        { ...sound("dlg", "A1", 0, 40, { ...flat, gainDb: 10 }), assetId: "th", sourceIn: 50 },
        { ...sound("bed", "A2", 0, 40, { ...flat, gainDb: -10 }), assetId: "mus" },
        { ...sound("whoosh", "A3", 20, 8, flat), assetId: "sfx" },
      ],
    );
    const { voices, dropped } = mixAt(s, media, 22);
    expect(voices.map((v) => v.clip.id)).toEqual(["dlg", "whoosh", "bed"]);
    expect(voices.map((v) => v.gain)).toEqual([amp(10), 1, expect.closeTo(amp(-10) * amp(-12), 12)]);
    expect(voices[0]!.time).toBeCloseTo(7.2, 12);
    expect(dropped).toBe(0);
  });

  it("hears a clip on its first frame when that frame isn't a whole number of samples (29.97 fps)", () => {
    const ntsc = { ...seqOf([track("A1", "dialogue")], []), fps: 30000 / 1001 };
    const media = [{ id: "m", kind: "audio", hasAudio: true } as MediaAsset];
    // Frame k starts at k × 1601.6 samples: only every fifth frame is whole.
    for (const start of [1, 2, 3, 4, 5, 7, 899]) {
      const s = { ...ntsc, clips: [sound("c", "A1", start, 30, flat)] };
      expect(mixAt(s, media, start).voices.map((v) => v.gain)).toEqual([1]);
      expect(mixAt(s, media, start + 29).voices).toHaveLength(1);
      expect(mixAt(s, media, start + 30).voices).toHaveLength(0);
      expect(mixAt(s, media, start - 1).voices).toHaveLength(0);
    }
  });

  it("plays at most the loudest MAX_VOICES and counts the rest", () => {
    const tracks = Array.from({ length: MAX_VOICES + 2 }, (_, i) => track(`A${i}`, "effects"));
    const clips = tracks.map((t, i) => sound(`c${i}`, t.id, 0, 10, { ...flat, gainDb: -i }));
    const { voices, dropped } = mixAt(seqOf(tracks, clips), [{ id: "m", kind: "audio", hasAudio: true } as MediaAsset], 5);
    expect(voices).toHaveLength(MAX_VOICES);
    expect(voices.at(-1)!.clip.id).toBe(`c${MAX_VOICES - 1}`);
    expect(dropped).toBe(2);
  });
});
