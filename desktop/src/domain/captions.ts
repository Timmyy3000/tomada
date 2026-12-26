import { heldBy } from "./layers";
import type { EditOp } from "./edits";
import type { CaptionStyle, CaptionTrack, Cue, Frames, Id, Sequence } from "./types";

/*
 * Captions (group 18): one CC track per sequence. Cues are start-inclusive, end-exclusive project frames, in time
 * order and never overlapping; a deleted cue leaves a gap. Recognition times stay as precise as they came until a
 * cue is made, when they're mapped to frames once (Alpha-UX/18 core.md).
 */

/** 18F: DM Sans Semibold, 72 px at project resolution, bottom centre, white, no outline and no backing (a shadow instead). */
export const DEFAULT_CAPTION_STYLE: CaptionStyle = { font: "DM Sans", weight: 600, size: 72, position: "bottom", background: "none", color: "#ffffff", outlineColor: "#000000", outline: 0 };

/** A word as recognition gives it: seconds on the project timeline. */
export interface TimedWord {
  text: string;
  start: number;
  end: number;
}

export const cuesOf = (seq: Sequence): Cue[] => seq.captions?.cues ?? [];

/** The cue showing at a frame, if any: not one that is hidden with its group. */
export const cueAt = (seq: Sequence, frame: Frames): Cue | undefined => cuesOf(seq).find((c) => c.start <= frame && frame < c.end && !heldBy(seq.layerGroups, c.group, "hidden"));

/** The words of a caption: what stands between white space. */
export const captionWords = (text: string): string[] => text.split(/\p{White_Space}+/u).filter(Boolean);
/** The seconds each word begins at when nobody has said: they share `length` seconds by how long they are, as the engine has them. */
export function guessedStarts(text: string, length: number): number[] {
  const weights = captionWords(text).map((w) => 2 * [...w].filter((c) => /[\p{Alphabetic}\p{N}]/u.test(c)).length + 3);
  const all = weights.reduce((a, b) => a + b, 0);
  const until = Math.max(0, Math.floor(length * 1000));
  let gone = 0;
  return weights.map((w) => {
    const at = Math.floor((until * gone) / all);
    gone += w;
    return at / 1000;
  });
}
/** The frame of the film each word of a caption is spoken from. */
export function spokenFrom(cue: Cue, fps: number): Frames[] {
  const words = cue.words?.length === captionWords(cue.text).length ? cue.words : guessedStarts(cue.text, (cue.end - cue.start) / fps).map((s) => Math.ceil(s * fps - 1e-6));
  return words.map((w) => cue.start + w);
}
/** The colour of the spoken word, or of the box behind it. */
export const litOf = (s: CaptionStyle): string => s.highlight ?? (s.look === "pop" ? s.color : "#ffd60a");
/** Black or white, whichever is read better on a colour. */
export function onColour(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as [number, number, number];
  return 0.299 * r + 0.587 * g + 0.114 * b > 140 ? "#111111" : "#ffffff";
}
/** Where the middle of a caption goes that has a place of its own: there, but 5% from every edge with its box and outline, as far as it fits. */
export function placedMiddle(at: { x: number; y: number }, block: { width: number; height: number }, around: number, frame: { width: number; height: number }): { x: number; y: number } {
  const along = (v: number, size: number, all: number) => {
    const least = 0.05 * all + size / 2 + around;
    return least >= all / 2 ? all / 2 : Math.min(Math.max(v, least), all - least);
  };
  return { x: along(at.x, block.width, frame.width), y: along(at.y, block.height, frame.height) };
}

/** A cue's style: its own fields over the track's. */
export const styleOf = (track: CaptionTrack, cue?: Cue): CaptionStyle => ({ ...track.style, ...cue?.style });

let made = 0;
const newCueId = () => `cue-${Date.now().toString(36)}-${++made}`;

/** A new CC track holding these cues, in the default style. */
export const captionTrack = (cues: Cue[], source?: CaptionTrack["source"]): CaptionTrack => ({
  id: "cc",
  cues,
  style: { ...DEFAULT_CAPTION_STYLE },
  ...(source ? { source } : {}),
});

/** Where a line of recognised words ends: a sentence's end, a pause, or a line about this long. */
const MAX_LINE = 42;
const PAUSE_S = 0.7;

/**
 * Lines of timed words as cues. A cue starts on its first word's frame and ends on its last word's, at least a
 * frame long, and never past the next cue's start.
 */
export function cuesFromWords(words: TimedWord[], fps: number): Cue[] {
  const lines: TimedWord[][] = [];
  let line: TimedWord[] = [];
  for (const [i, w] of words.entries()) {
    line.push(w);
    const next = words[i + 1];
    const text = line.map((x) => x.text).join(" ");
    if (!next || /[.!?]$/.test(w.text) || next.start - w.end >= PAUSE_S || `${text} ${next.text}`.length > MAX_LINE) {
      lines.push(line);
      line = [];
    }
  }
  const cues = lines.map((l) => {
    const text = l.map((x) => x.text).join(" ");
    const start = Math.round(l[0]!.start * fps);
    // A word as recognition gives it can be several, as "New York".
    let last = 0;
    const spoken = l.flatMap((x) => captionWords(x.text).map(() => (last = Math.max(last, Math.round(x.start * fps) - start))));
    return { id: newCueId(), start, end: Math.max(start + 1, Math.round(l[l.length - 1]!.end * fps)), text, heard: text, words: spoken };
  });
  for (const [i, c] of cues.entries()) {
    const next = cues[i + 1];
    if (next && c.end > next.start) c.end = Math.max(c.start + 1, next.start);
  }
  return cues;
}

/** Why a set of cues can't be a caption track, with the first affected cue (1-based), or null. */
export function cuesProblem(cues: Pick<Cue, "start" | "end" | "text">[]): { cue: number; reason: string } | null {
  for (const [i, c] of cues.entries()) {
    if (!c.text.trim()) return { cue: i + 1, reason: "It has no text." };
    if (c.end <= c.start) return { cue: i + 1, reason: "It ends before it starts." };
    const prev = cues[i - 1];
    if (prev && c.start < prev.end) return { cue: i + 1, reason: "It overlaps the caption before it." };
  }
  return null;
}

const SRT_TIME = /^(\d{1,2}):(\d{2}):(\d{2})[,.](\d{1,3})$/;
const srtSeconds = (t: string) => {
  const m = SRT_TIME.exec(t.trim());
  return m ? Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3]) + Number(m[4]!.padEnd(3, "0")) / 1000 : null;
};

/**
 * An SRT file as cues, checked before anything is committed: each block's times map to frames once (start rounded
 * down, end up) and its lines keep their breaks. Cues that touch in the file but land on the same frame after
 * rounding are made to touch; only times that overlap in the file are refused. An error names the first affected
 * cue and why.
 */
export function parseSrt(text: string, fps: number): { cues: Cue[] } | { error: { cue: number; reason: string } } {
  const blocks = text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").trim().split(/\n\s*\n/).filter((b) => b.trim());
  if (!blocks.length) return { error: { cue: 1, reason: "The file has no captions." } };
  const cues: Cue[] = [];
  const times: [number, number][] = [];
  for (const [i, block] of blocks.entries()) {
    const lines = block.split("\n");
    // The counter line is optional in practice; the times line is the first with an arrow.
    const at = lines.findIndex((l) => l.includes("-->"));
    if (at < 0 || at > 1) return { error: { cue: i + 1, reason: "Its times are missing." } };
    const [from, to] = lines[at]!.split("-->").map((t) => srtSeconds(t.trim().split(/\s+/)[0] ?? ""));
    if (from == null || to == null) return { error: { cue: i + 1, reason: "Its times aren’t in SRT form (00:00:01,000 --> 00:00:02,500)." } };
    const start = Math.floor(from * fps + 1e-9);
    const prev = cues[i - 1];
    if (prev && from < times[i - 1]![1]) return { error: { cue: i + 1, reason: "It overlaps the caption before it." } };
    if (prev && prev.end > start) prev.end = Math.max(prev.start + 1, start);
    times.push([from, to]);
    cues.push({ id: newCueId(), start, end: Math.max(Math.ceil(to * fps - 1e-9), start + (to > from ? 1 : 0)), text: lines.slice(at + 1).join("\n").trim() });
  }
  const problem = cuesProblem(cues);
  return problem ? { error: problem } : { cues };
}

/** Why a cue's edges can't go here: under a frame long, over a neighbour, or on a locked track. Null when they can. */
export function cueTimeProblem(track: CaptionTrack, cueId: Id, start: Frames, end: Frames): string | null {
  if (track.locked) return "The captions track is locked.";
  const i = track.cues.findIndex((c) => c.id === cueId);
  if (i < 0) return "That caption isn’t there any more.";
  if (start < 0) return "A caption can’t start before the timeline.";
  if (end - start < 1) return "A caption is at least a frame long.";
  const prev = track.cues[i - 1];
  const next = track.cues[i + 1];
  if ((prev && start < prev.end) || (next && end > next.start)) return "Captions can’t overlap.";
  return null;
}

type CaptionOp = Extract<EditOp, { type: "setCaptions" | "cueText" | "cueTime" | "removeCue" | "captionStyle" | "captionTrack" }>;

/** The sequence after a caption edit. An edit a locked track refuses, or that would break the cues, changes nothing. */
export function applyCaptionOp(seq: Sequence, op: CaptionOp): Sequence {
  if (op.type === "setCaptions") {
    // A locked track is never replaced or removed; unlock it first.
    if (seq.captions?.locked) return seq;
    if (!op.captions) {
      const { captions: _c, ...rest } = seq;
      return rest;
    }
    return { ...seq, captions: op.captions };
  }
  const track = seq.captions;
  if (!track) return seq;
  const withCues = (cues: Cue[]): Sequence => ({ ...seq, captions: { ...track, cues } });
  const mapCue = (id: Id, f: (c: Cue) => Cue) => withCues(track.cues.map((c) => (c.id === id ? f(c) : c)));
  switch (op.type) {
    case "captionTrack":
      return { ...seq, captions: { ...track, ...op.patch } };
    case "cueText":
      return track.locked ? seq : mapCue(op.cueId, ({ words, ...c }) => ({ ...c, text: op.text, ...(words && captionWords(op.text).length === words.length ? { words } : {}) }));
    case "cueTime": {
      const cue = track.cues.find((c) => c.id === op.cueId);
      if (!cue) return seq;
      const start = op.start ?? cue.start;
      const end = op.end ?? cue.end;
      return cueTimeProblem(track, op.cueId, start, end) ? seq : mapCue(op.cueId, (c) => ({ ...c, start, end, ...(c.words && start !== c.start && end === c.end ? { words: c.words.map((w) => Math.max(0, w + c.start - start)) } : {}) }));
    }
    case "removeCue":
      return track.locked ? seq : withCues(track.cues.filter((c) => c.id !== op.cueId));
    case "captionStyle": {
      if (track.locked) return seq;
      if (op.cueId) {
        return mapCue(op.cueId, (c) => {
          const style = op.patch ? { ...c.style, ...op.patch } : undefined;
          const { style: _s, ...rest } = c;
          return style ? { ...rest, style } : rest;
        });
      }
      return { ...seq, captions: { ...track, style: op.patch ? { ...track.style, ...op.patch } : { ...DEFAULT_CAPTION_STYLE } } };
    }
  }
}

/**
 * What an audio track plays, as a short stamp: the clips on it, where and from where. Captions keep the stamp of
 * the audio they came from, so a change to it shows "Audio changed. Generate captions again." (18H).
 */
export function audioStamp(seq: Sequence, trackId: Id): string {
  const text = JSON.stringify(seq.clips.filter((c) => c.trackId === trackId && !c.text).map((c) => [c.assetId, c.start, c.sourceIn, c.duration, ...(c.speed === undefined ? [] : [c.speed]), ...(c.ramps ? [c.ramps] : [])]));
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (Math.imul(h, 31) + text.charCodeAt(i)) | 0;
  return (h >>> 0).toString(36);
}

/** Whether the audio the captions came from has changed since. */
export const audioChanged = (seq: Sequence): boolean => !!seq.captions?.source && audioStamp(seq, seq.captions.source.trackId) !== seq.captions.source.stamp;

/** Where a dragged cue edge may sit: on a frame, a frame from its other edge, never over a neighbour or before 0. */
export function clampCueEdge(cues: Cue[], cueId: Id, edge: "start" | "end", frame: number): Frames {
  const i = cues.findIndex((c) => c.id === cueId);
  const c = cues[i]!;
  const f = Math.round(frame);
  if (edge === "start") return Math.min(Math.max(f, cues[i - 1]?.end ?? 0), c.end - 1);
  return Math.max(Math.min(f, cues[i + 1]?.start ?? Number.MAX_SAFE_INTEGER), c.start + 1);
}

/** A drag readout to a tenth of a second: "0:15.5". */
export function formatTenths(f: Frames, fps: number): string {
  const tenths = Math.floor((f / fps) * 10 + 1e-6);
  const s = Math.floor(tenths / 10);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}.${tenths % 10}`;
}
