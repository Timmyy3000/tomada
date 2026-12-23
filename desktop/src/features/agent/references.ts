import { clipName } from "../../domain/clips";
import { clipEnd } from "../../domain/edits";
import { formatCompact, formatDuration, parseClock } from "../../domain/time";
import type { Clip, ContextReference, Frames, Project, ReferenceTarget, Track } from "../../domain/types";
import { posterUrl } from "../media/posters";

let counter = 0;
export const refId = () => `ref-${Date.now().toString(36)}-${(counter++).toString(36)}`;
export const toReference = (target: ReferenceTarget): ContextReference => ({ id: refId(), target });

export const formatRange = (start: Frames, end: Frames, fps: number) => `${formatCompact(start, fps)}–${formatCompact(end, fps)}`;

/** The same, to read. The dash stays in the label that goes to the agent, by which two references are told apart. */
const spoken = (start: Frames, end: Frames, fps: number) => `${formatCompact(start, fps)} to ${formatCompact(end, fps)}`;

/** Short text for a chip or the frozen summary under a sent message. */
export function describeTarget(t: ReferenceTarget, fps: number): string {
  switch (t.kind) {
    case "clip":
    case "layers":
    case "captions":
      return `${t.label}, ${spoken(t.start, t.end, fps)}`;
    case "track":
      return `${t.label}, whole track`;
    case "range":
      return spoken(t.start, t.end, fps);
    case "source":
      return t.sourceIn !== undefined && t.sourceOut !== undefined
        ? `${t.label}, source ${spoken(t.sourceIn, t.sourceOut, fps)}`
        : `${t.label}, source`;
  }
}

/** Shorter, on a chip in the composer: a clip, text or graphic by where it starts. */
export const chipText = (t: ReferenceTarget, fps: number) => ("start" in t && t.kind !== "range" ? `${t.label}, ${formatCompact(t.start, fps)}` : describeTarget(t, fps));

export function clipTarget(project: Project, clip: Clip): ReferenceTarget {
  const track = project.sequence.tracks.find((t) => t.id === clip.trackId);
  return { kind: "clip", clipId: clip.id, label: clipName(project.media, clip, "Clip"), trackRef: track?.ref ?? "", start: clip.start, end: clipEnd(clip) };
}

export type Mention =
  | { key: string; kind: "clip"; atPlayhead: boolean; clip: Clip; track: Track | undefined; thumb: string | undefined; name: string; detail: string; target: ReferenceTarget }
  | { key: string; kind: "track"; track: Track; name: string; detail: string; target: ReferenceTarget }
  | { key: string; kind: "range"; name: string; detail: string; target: ReferenceTarget };

/** The "@query" token that ends at the caret, if any. */
export function mentionToken(text: string, caret: number): { start: number; query: string } | null {
  const m = /(^|\s)@([^\s@]*)$/.exec(text.slice(0, caret));
  if (!m) return null;
  return { start: caret - m[2]!.length - 1, query: m[2]! };
}

const CLOCK = String.raw`\d+:\d{2}(?::\d{2})?`;
const RANGE = new RegExp(`^(${CLOCK})\\s*[-–]\\s*(${CLOCK})$`);

export function parseRange(query: string, fps: number): { start: Frames; end: Frames } | null {
  const m = RANGE.exec(query.trim());
  if (!m) return null;
  const start = parseClock(m[1]!, fps);
  const end = parseClock(m[2]!, fps);
  if (start === null || end === null || end <= start) return null;
  return { start, end };
}

/** Candidates for the @ menu: a typed range first, then the clips at the playhead, the others in timeline order, then tracks. */
export function mentionCandidates(project: Project, query: string, frame: Frames = -1): Mention[] {
  const { fps, tracks, clips } = project.sequence;
  const q = query.toLowerCase();
  const out: Mention[] = [];
  const range = parseRange(query, fps);
  if (range) {
    const label = formatRange(range.start, range.end, fps);
    out.push({ key: `range-${range.start}-${range.end}`, kind: "range", name: `Range, ${formatDuration(range.end - range.start, fps)}`, detail: spoken(range.start, range.end, fps), target: { kind: "range", ...range, label } });
  }
  const trackOrder = new Map(tracks.map((t, i) => [t.id, i]));
  const here = (c: Clip) => c.start <= frame && frame < clipEnd(c);
  const ordered = [...clips].sort((a, b) => Number(here(b)) - Number(here(a)) || a.start - b.start || (trackOrder.get(a.trackId) ?? 0) - (trackOrder.get(b.trackId) ?? 0));
  for (const clip of range ? [] : ordered) {
    const asset = project.media.find((m) => m.id === clip.assetId);
    const track = tracks.find((t) => t.id === clip.trackId);
    const name = clipName(project.media, clip, "Clip");
    if (q && !name.toLowerCase().includes(q) && !(track?.ref.toLowerCase().startsWith(q) ?? false)) continue;
    out.push({
      key: `clip-${clip.id}`,
      kind: "clip",
      atPlayhead: here(clip),
      clip,
      track,
      thumb: posterUrl(asset),
      name,
      detail: spoken(clip.start, clipEnd(clip), fps),
      target: clipTarget(project, clip),
    });
  }
  if (!range) {
    for (const track of tracks) {
      if (q && !track.ref.toLowerCase().startsWith(q) && !"track".startsWith(q)) continue;
      const n = clips.filter((c) => c.trackId === track.id).length;
      out.push({ key: `track-${track.id}`, kind: "track", track, name: `${track.ref}, whole track`, detail: n === 1 ? "1 clip" : `${n} clips`, target: { kind: "track", trackId: track.id, label: track.ref } });
    }
  }
  return out;
}

/**
 * Keep track of a character position (the "@" that armed a pick) across an
 * edit from `prev` to `next`. Edits after it leave it alone, edits before it
 * shift it, and an edit that removes or replaces it returns null.
 */
export function shiftAnchor(prev: string, next: string, at: number): number | null {
  if (prev === next) return at;
  let p = 0;
  const max = Math.min(prev.length, next.length);
  while (p < max && prev[p] === next[p]) p++;
  let s = 0;
  while (s < max - p && prev[prev.length - 1 - s] === next[next.length - 1 - s]) s++;
  // Changed span: prev[p, prev.length - s) became next[p, next.length - s).
  if (at < p) return at;
  if (at >= prev.length - s) return at + (next.length - prev.length);
  return null;
}
