import { heldBy } from "./layers";
import { eased } from "./easing";
import { clipEnd, isAudible } from "./edits";
import { soundOf, valueAt } from "./properties";
import { asFilmed } from "./speed";
import type { Clip, Ease, Frames, Id, MediaAsset, Sequence, Track, TrackRole } from "./types";

/*
 * The level of every sound clip at an instant, as the engine mixes it
 * (docs/audio.md, "Sound levels"): one factor per sample,
 * (fade in × fade out) × level changes × clip gain × duck. Every fade, ramp,
 * attack and recovery is a straight line of amplitude in n + 1 equal steps.
 * Muted tracks, and unsoloed ones while another is soloed, are silent.
 *
 * Sample positions follow the engine's rules (ceil of seconds × rate for
 * edges, floor for lengths). The app places clips on frames, so an engine edge
 * that is not on a frame lands up to half a frame off here: close enough for a
 * preview, and checked against render_audio in the engine integration test.
 */

/** A level change on part of a clip (set_gain). Seconds on the clip's own clock. */
export interface LevelChange {
  /** The engine's id for it (set_gain replaces by id); absent on a demo clip's level until it is edited. */
  id?: string;
  offset: number;
  duration: number;
  gainDb: number;
  /** Seconds each ramp takes, inside the interval. 0 is a step. */
  ramp: number;
}

/** A key of a clip's level (property gain). Seconds from the clip's start; it can lie before or after the clip. */
export interface LevelKey {
  at: number;
  db: number;
  ease: Ease;
}

/** A clip's levels in seconds, as the engine stores them. */
export interface ClipLevels {
  gains: LevelChange[];
  fadeIn: number;
  fadeOut: number;
  /** Whole-clip gain (set_clip_gain, contract 0.16.0). */
  gainDb: number;
  /** In time order, never empty. While there are any, `gainDb` isn't heard. */
  keys?: LevelKey[];
}

/** A track that goes down while clips on tracks with these roles play (set_duck). Seconds. */
export interface TrackDuck {
  by: TrackRole[];
  depthDb: number;
  attack: number;
  recovery: number;
}

export const MIX_RATE = 48_000;
/** Most sounds the preview plays at once; the quietest are left out. */
export const MAX_VOICES = 8;

const amp = (db: number) => 10 ** (db / 20);

/** The clip's own level at `sec` from its start, in dB: its keys', as the engine reads them (docs/audio.md), or its gain. */
export function clipDbAt(lv: ClipLevels, sec: number): number {
  if (!lv.keys) return lv.gainDb;
  const after = lv.keys.findIndex((k) => k.at > sec);
  const [a, b] = [lv.keys.at(after < 0 ? -1 : after - 1)!, lv.keys[after]];
  if (after === 0) return b!.db;
  if (!b) return a.db;
  return Math.min(24, Math.max(-120, a.db + (b.db - a.db) * eased(b.ease, (sec - a.at) / (b.at - a.at))));
}
/** The master fader as a linear factor on the sum of the heard tracks (1 when not set). */
export const masterAmp = (seq: Sequence) => (seq.masterGainDb ? amp(seq.masterGainDb) : 1);

const SOUND_ROLES: TrackRole[] = ["audio", "dialogue", "voiceover", "music", "effects"];
const isSoundTrack = (t: Track | undefined): t is Track => !!t && SOUND_ROLES.includes(t.role) && !t.hidden;

/** A track is heard when it is a sound track, not muted, and soloed if any track is. */
export function heard(seq: Sequence, trackId: Id): boolean {
  return isSoundTrack(seq.tracks.find((t) => t.id === trackId)) && isAudible(seq, trackId);
}

/** A part of the film that is hidden is silent, and nothing ducks under it. */
const silenced = (seq: Sequence, c: Clip) => heldBy(seq.layerGroups, c.group, "hidden");

/** Only the engine plays it: a scene, one at another speed than it was recorded, made from a recipe, or with effects on its sound. */
const byEngine = (c: Clip) => !!c.scene || !asFilmed(c) || !!c.made || !!c.effects?.some((e) => !e.bypass);

/** Whether a clip is heard that only the engine can play. */
export const heardByEngine = (seq: Sequence, at?: Frames): boolean =>
  seq.clips.some((c) => byEngine(c) && heard(seq, c.trackId) && !silenced(seq, c) && (at === undefined || (at >= c.start && at < clipEnd(c))));

/** The engine's levels, or the demo's per-clip sound in the same terms. */
export function levelsOf(c: Clip, fps: number, frame: Frames): ClipLevels {
  if (c.levels) return c.levels;
  const s = soundOf(c);
  return { gains: [], fadeIn: s.fadeIn / fps, fadeOut: s.fadeOut / fps, gainDb: valueAt(c, { property: "volume" }, frame) };
}

/** First sample and the sample after the last, on the timeline. */
function span(c: Clip, fps: number, rate: number): [number, number] {
  return [Math.ceil((c.start / fps) * rate), Math.ceil((clipEnd(c) / fps) * rate)];
}

/** How far down a ducking track is at sample n: 0 untouched, 1 at full depth. The deepest clip wins. */
function duckWeight(seq: Sequence, track: Track, duck: TrackDuck, n: number, rate: number): number {
  const a = Math.floor(duck.attack * rate);
  const r = Math.floor(duck.recovery * rate);
  let w = 0;
  for (const c of seq.clips) {
    if (c.trackId === track.id || !heard(seq, c.trackId) || silenced(seq, c)) continue;
    const role = seq.tracks.find((t) => t.id === c.trackId)!.role;
    if (!duck.by.includes(role)) continue;
    const [first, end] = span(c, seq.fps, rate);
    if (n >= first && n < end) return 1;
    if (n >= first - a && n < first) w = Math.max(w, (n - (first - a) + 1) / (a + 1));
    else if (n >= end && n < end + r) w = Math.max(w, (end + r - n) / (r + 1));
  }
  return w;
}

/** The linear level of a sound clip at timeline second t: 0 outside it or when its track isn't heard. */
export function levelAt(seq: Sequence, c: Clip, t: number, rate = MIX_RATE): number {
  if (!heard(seq, c.trackId) || silenced(seq, c)) return 0;
  const [first, end] = span(c, seq.fps, rate);
  const n = Math.floor(t * rate);
  const i = n - first;
  const len = end - first;
  if (i < 0 || i >= len) return 0;
  const lv = levelsOf(c, seq.fps, Math.floor(t * seq.fps));

  let f = 1;
  const fi = Math.floor(lv.fadeIn * rate);
  if (i < fi) f *= (i + 1) / (fi + 1);
  const fo = Math.floor(lv.fadeOut * rate);
  if (len - 1 - i < fo) f *= (len - i) / (fo + 1);

  const clipStart = c.start / seq.fps;
  for (const g of lv.gains) {
    const a = Math.ceil((clipStart + g.offset) * rate) - first;
    const b = Math.ceil((clipStart + g.offset + g.duration) * rate) - first;
    if (i < a || i >= b) continue;
    const r = Math.floor(g.ramp * rate);
    const w = Math.min(1, (i - a + 1) / (r + 1), (b - i) / (r + 1));
    f *= 1 + (amp(g.gainDb) - 1) * w;
  }
  f *= amp(clipDbAt(lv, n / rate - clipStart));

  const track = seq.tracks.find((x) => x.id === c.trackId)!;
  // The track's fader, beside the clip's level (engine 0.18). The master level is on the sum: masterAmp.
  if (track.gainDb) f *= amp(track.gainDb);
  if (track.duck) {
    const w = duckWeight(seq, track, track.duck, n, rate);
    if (w > 0) f *= 1 + (amp(track.duck.depthDb) - 1) * w;
  }
  return f;
}

export interface Voice {
  clip: Clip;
  asset: MediaAsset;
  /** Seconds into the source file. */
  time: number;
  /** Linear level, as the engine would mix it. */
  gain: number;
}

/**
 * Every heard sound clip under the playhead with its level, loudest first, at
 * most MAX_VOICES. `dropped` counts the quietest left out.
 */
export function mixAt(seq: Sequence, media: MediaAsset[], frame: Frames): { voices: Voice[]; dropped: number } {
  // The first sample at or after the frame, the rule clip edges follow (ceil). floor would land one sample
  // before a clip whose first frame isn't a whole number of samples (4 in 5 frames at 29.97 fps) and drop it.
  const t = (Math.ceil((frame / seq.fps) * MIX_RATE) + 0.5) / MIX_RATE;
  const voices: Voice[] = [];
  for (const c of seq.clips) {
    if (frame < c.start || frame >= clipEnd(c)) continue;
    const asset = media.find((m) => m.id === c.assetId);
    if (!asset || !(asset.kind === "audio" || asset.hasAudio)) continue;
    const track = seq.tracks.find((x) => x.id === c.trackId);
    if (!isSoundTrack(track)) continue;
    const gain = levelAt(seq, c, t);
    if (gain <= 0) continue;
    // Without the engine there is no sound of it, not the wrong one.
    if (byEngine(c)) continue;
    voices.push({ clip: c, asset, time: (frame - c.start + c.sourceIn) / seq.fps, gain });
  }
  voices.sort((a, b) => b.gain - a.gain);
  return { voices: voices.slice(0, MAX_VOICES), dropped: Math.max(0, voices.length - MAX_VOICES) };
}
