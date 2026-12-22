import { formatCompact } from "../../domain/time";
import type { Frames, Track, TrackColor, TrackRole } from "../../domain/types";

/*
 * Track roles and clip colours are labels for people and the agent. Changing
 * either never changes the mix, compositing or the rendered video.
 */

export const ROLE_LABEL: Record<TrackRole, string> = {
  video: "Video",
  broll: "B-roll",
  overlay: "Inset",
  image: "Image",
  title: "Title",
  audio: "Audio",
  dialogue: "Dialogue",
  voiceover: "Voiceover",
  music: "Music",
  effects: "Effects",
};

const PICTURE_ROLES: TrackRole[] = ["video", "broll", "overlay", "image", "title"];
/** Audio roles are provisional; "audio" is the generic fallback. */
const AUDIO_ROLES: TrackRole[] = ["audio", "dialogue", "voiceover", "music", "effects"];

export const isAudioRole = (role: TrackRole) => AUDIO_ROLES.includes(role);
/** A track's kind (sound or picture) is fixed; only its role label changes. */
export const isAudioTrack = (t: Pick<Track, "role">) => isAudioRole(t.role);
export const rolesFor = (t: Track): TrackRole[] => (isAudioTrack(t) ? AUDIO_ROLES : PICTURE_ROLES);

export const TRACK_COLORS: TrackColor[] = ["teal", "blue", "violet", "green", "amber", "rose"];

/** Automatic colour per role when the track has no override (10D: title violet, music amber, effects rose). */
export const ROLE_COLOR: Record<TrackRole, TrackColor> = {
  video: "blue",
  broll: "blue",
  overlay: "teal",
  image: "violet",
  title: "violet",
  audio: "green",
  dialogue: "green",
  voiceover: "green",
  music: "amber",
  effects: "rose",
};

export const clipColor = (t: Track): TrackColor => t.color ?? ROLE_COLOR[t.role];

/** What a clip looks like while its track has no colour of its own: by what it is. */
export type ClipTone = "video" | "text" | "graphic" | "audio" | "music";
export const clipTone = (t: Pick<Track, "role">, text: boolean): ClipTone => (text ? "text" : t.role === "music" ? "music" : isAudioTrack(t) ? "audio" : "video");

/** CSS custom property holding a swatch (tokens.css). */
export const colorVar = (c: TrackColor) => `var(--track-${c})`;

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
export const colorName = (c: TrackColor) => `${cap(c)} clip colour`;

/** The role a track was created with; stored on the track so reordering can't change it. */
export const defaultRole = (t: Track): TrackRole => t.initialRole;

/**
 * A ruler drag in pick mode becomes a range reference. Returns null for a
 * plain click (less than one frame or under the pixel threshold).
 */
export function rulerPickRange(
  a: Frames,
  b: Frames,
  fps: number,
  pixels = Infinity,
  minPixels = 3,
): { kind: "range"; start: Frames; end: Frames; label: string } | null {
  const start = Math.max(0, Math.min(a, b));
  const end = Math.max(a, b);
  if (end - start < 1 || pixels < minPixels) return null;
  return { kind: "range", start, end, label: `${formatCompact(start, fps)}–${formatCompact(end, fps)}` };
}

/** "0:11–0:14 · 3 s" for the range readout while picking. */
export function rangeReadout(start: Frames, end: Frames, fps: number): string {
  const lo = Math.min(start, end);
  const hi = Math.max(start, end);
  const secs = (hi - lo) / fps;
  const len = secs >= 10 || Number.isInteger(secs) ? String(Math.round(secs)) : secs.toFixed(1);
  return `${formatCompact(lo, fps)}–${formatCompact(hi, fps)} · ${len} s`;
}
