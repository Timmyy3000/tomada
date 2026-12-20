import { clipEnd, type EditOp } from "../../domain/edits";
import { formatCompact } from "../../domain/time";
import type { Clip, Frames, Id, MediaAsset, Sequence, Track } from "../../domain/types";
import { isAudioTrack } from "./trackStyle";

/*
 * Pure drag and placement math for the timeline. Components keep pointer state;
 * everything that decides a frame, a track or a label lives here so it can be
 * tested without a layout engine.
 */

export interface SnapTarget {
  frame: Frames;
  label: string;
}

const nameOf = (media: MediaAsset[], assetId: Id) => media.find((m) => m.id === assetId)?.name ?? "clip";

/** Snap targets: cut start, playhead and the edges of every clip not being dragged. */
export function snapTargets(seq: Sequence, media: MediaAsset[], exclude: Id[], playhead: Frames): SnapTarget[] {
  const out: SnapTarget[] = [
    { frame: playhead, label: "Snaps to playhead" },
    { frame: 0, label: "Snaps to start" },
  ];
  for (const c of seq.clips) {
    if (exclude.includes(c.id)) continue;
    const n = nameOf(media, c.assetId);
    out.push({ frame: c.start, label: `Snaps to start of ${n}` }, { frame: clipEnd(c), label: `Snaps to end of ${n}` });
  }
  return out;
}

/** Smallest correction that puts one of `edges` on a target within `threshold`. Earlier targets win ties. */
export function nearestSnap(edges: Frames[], targets: SnapTarget[], threshold: Frames): { offset: Frames; target: SnapTarget } | null {
  let best: { offset: Frames; target: SnapTarget } | null = null;
  for (const t of targets) {
    for (const e of edges) {
      const offset = t.frame - e;
      if (Math.abs(offset) > threshold) continue;
      if (!best || Math.abs(offset) < Math.abs(best.offset)) best = { offset, target: t };
    }
  }
  return best;
}

export interface DragContext {
  seq: Sequence;
  media: MediaAsset[];
  playhead: Frames;
  snapping: boolean;
  threshold: Frames;
}

const isLocked = (seq: Sequence, trackId: Id) => seq.tracks.find((t) => t.id === trackId)?.locked ?? false;

/** Delta for moving `clipIds` by a raw pointer delta, snapping either edge of any moved clip. */
export function moveDelta(ctx: DragContext, clipIds: Id[], raw: Frames): { delta: Frames; snap: SnapTarget | null } {
  const moving = ctx.seq.clips.filter((c) => clipIds.includes(c.id) && !isLocked(ctx.seq, c.trackId));
  if (moving.length === 0) return { delta: 0, snap: null };
  const minStart = Math.min(...moving.map((c) => c.start));
  let delta = Math.max(raw, -minStart);
  let snap: SnapTarget | null = null;
  if (ctx.snapping) {
    const edges = moving.flatMap((c) => [c.start + delta, clipEnd(c) + delta]);
    const hit = nearestSnap(edges, snapTargets(ctx.seq, ctx.media, clipIds, ctx.playhead), ctx.threshold);
    if (hit && delta + hit.offset >= -minStart) {
      delta += hit.offset;
      snap = hit.target;
    }
  }
  return { delta, snap };
}

/** Bounds matching applyEdit's trim rules. */
export function clampTrim(clip: Clip, edge: "start" | "end", delta: Frames, assetDuration: Frames): Frames {
  if (edge === "start") return Math.min(Math.max(delta, -clip.sourceIn, -clip.start), clip.duration - 1);
  return Math.min(Math.max(delta, 1 - clip.duration), assetDuration - clip.sourceIn - clip.duration);
}

export function trimDelta(ctx: DragContext, clip: Clip, edge: "start" | "end", raw: Frames, assetDuration: Frames): { delta: Frames; snap: SnapTarget | null } {
  let delta = clampTrim(clip, edge, raw, assetDuration);
  let snap: SnapTarget | null = null;
  if (ctx.snapping) {
    const edgeFrame = (edge === "start" ? clip.start : clipEnd(clip)) + delta;
    const exclude = [clip.id, ...ctx.seq.clips.filter((c) => c.linkId && c.linkId === clip.linkId).map((c) => c.id)];
    const hit = nearestSnap([edgeFrame], snapTargets(ctx.seq, ctx.media, exclude, ctx.playhead), ctx.threshold);
    if (hit) {
      const snapped = clampTrim(clip, edge, delta + hit.offset, assetDuration);
      if (snapped === delta + hit.offset) {
        delta = snapped;
        snap = hit.target;
      }
    }
  }
  return { delta, snap };
}

/** "6 s", "1.5 s", "12 s". */
export function formatSeconds(f: Frames, fps: number): string {
  const s = Math.round((f / fps) * 10) / 10;
  return `${Number.isInteger(s) ? s : s.toFixed(1)} s`;
}

/** Shown while trimming: "End 0:18 · 6 s of 8 s used · 2 s trimmed". */
export function trimReadout(clip: Clip, edge: "start" | "end", delta: Frames, assetDuration: Frames, fps: number): string {
  const start = edge === "start" ? clip.start + delta : clip.start;
  const duration = edge === "start" ? clip.duration - delta : clip.duration + delta;
  const at = edge === "start" ? `Start ${formatCompact(start, fps)}` : `End ${formatCompact(start + duration, fps)}`;
  return `${at} · ${formatSeconds(duration, fps)} of ${formatSeconds(assetDuration, fps)} used · ${formatSeconds(Math.max(0, assetDuration - duration), fps)} trimmed`;
}

/** "6 frames earlier", "1 frame later", "2 s later". */
export function describeShift(delta: Frames, fps: number): string {
  const dir = delta < 0 ? "earlier" : "later";
  const n = Math.abs(delta);
  if (n < fps) return `${n} ${n === 1 ? "frame" : "frames"} ${dir}`;
  return `${formatSeconds(n, fps)} ${dir}`;
}

export function moveLabel(names: string[], delta: Frames, fps: number, toTrack?: Track): string {
  const who = names.length === 1 ? names[0]! : `${names.length} clips`;
  if (toTrack && delta === 0) return `Moved ${who} to ${toTrack.ref}`;
  const shift = `Moved ${who} ${describeShift(delta, fps)}`;
  return toTrack ? `${shift} on ${toTrack.ref}` : shift;
}

export function trimLabel(name: string, edge: "start" | "end", delta: Frames, fps: number): string {
  const n = formatSeconds(Math.abs(delta), fps);
  const longer = edge === "end" ? delta > 0 : delta < 0;
  return `${longer ? "Extended" : "Trimmed"} the ${edge} of ${name} by ${n}`;
}

/* Placement of new clips (drop from media, Add from Source). */

export const isPictureTrack = (t: Track) => !isAudioTrack(t);
export const fitsTrack = (t: Track, kind: MediaAsset["kind"]) => (kind === "audio" ? isAudioTrack(t) : isPictureTrack(t));

const overlaps = (c: Clip, start: Frames, end: Frames) => c.start < end && clipEnd(c) > start;

export function trackFree(seq: Sequence, trackId: Id, start: Frames, end: Frames, exclude: Id[] = []): boolean {
  return !seq.clips.some((c) => c.trackId === trackId && !exclude.includes(c.id) && overlaps(c, start, end));
}

/**
 * Track for a new clip. `preferredId` is the hovered track (drop) or undefined
 * (Add from Source → V1 for picture, A1 for sound). When the preferred picture
 * track is occupied there, the first free unlocked picture track above it is
 * used so nothing is covered by accident. Returns null when the preferred track
 * is locked or can't hold this kind of media.
 */
export function chooseTrack(seq: Sequence, kind: MediaAsset["kind"], start: Frames, end: Frames, preferredId?: Id): Track | null {
  const usable = seq.tracks.filter((t) => fitsTrack(t, kind) && !t.locked);
  let pref: Track | undefined;
  if (preferredId !== undefined) {
    pref = seq.tracks.find((t) => t.id === preferredId);
    if (!pref || !fitsTrack(pref, kind) || pref.locked) return null;
  } else {
    pref = kind === "audio" ? usable[0] : (usable.find((t) => t.role === "video") ?? usable[usable.length - 1]);
  }
  if (!pref) return null;
  if (kind === "audio" || trackFree(seq, pref.id, start, end)) return pref;
  const idx = seq.tracks.indexOf(pref);
  for (let i = idx - 1; i >= 0; i--) {
    const t = seq.tracks[i]!;
    if (isPictureTrack(t) && !t.locked && trackFree(seq, t.id, start, end)) return t;
  }
  return pref;
}

/** Plain consequence of placing picture on `trackId` over [start, end). */
export function placementConsequence(seq: Sequence, media: MediaAsset[], trackId: Id, start: Frames, end: Frames): string | null {
  const idx = seq.tracks.findIndex((t) => t.id === trackId);
  const track = seq.tracks[idx];
  if (!track) return null;
  const same = seq.clips.find((c) => c.trackId === trackId && overlaps(c, start, end));
  if (same) return `Covers part of ${nameOf(media, same.assetId)} on ${track.ref}.`;
  if (!isPictureTrack(track)) return null;
  for (const t of seq.tracks.slice(idx + 1)) {
    if (!isPictureTrack(t) || t.hidden) continue;
    const under = seq.clips.find((c) => c.trackId === t.id && overlaps(c, start, end));
    if (!under) continue;
    const name = nameOf(media, under.assetId);
    const sound = seq.clips.some(
      (c) => c.id !== under.id && c.linkId && c.linkId === under.linkId && !seq.tracks.find((x) => x.id === c.trackId)?.muted,
    );
    return `Shows over ${name}.${sound ? " Its sound keeps playing." : ""}`;
  }
  return null;
}

let seed = 0;
export const newClipId = () => `c-${Date.now().toString(36)}-${(seed++).toString(36)}`;

/**
 * Edits that add `asset` at `start`: the picture (or sound) clip, plus a linked
 * sound clip on the first unlocked audio track when a video has audio.
 */
export function insertOps(seq: Sequence, asset: MediaAsset, trackId: Id, start: Frames, sourceIn: Frames, duration: Frames): EditOp[] {
  const audioTrack = asset.kind === "video" && asset.hasAudio ? seq.tracks.find((t) => isAudioTrack(t) && !t.locked) : undefined;
  const linkId = audioTrack ? `l-${newClipId()}` : undefined;
  const base = { assetId: asset.id, start, sourceIn, duration };
  const ops: EditOp[] = [{ type: "insert", id: newClipId(), clip: { ...base, trackId, ...(linkId ? { linkId } : {}) } }];
  if (audioTrack && linkId) ops.push({ type: "insert", id: newClipId(), clip: { ...base, trackId: audioTrack.id, linkId } });
  return ops;
}

/** Clips a split at `at` affects: the selection if any of it spans the playhead, else everything under it. */
export function splitTargets(seq: Sequence, selected: Id[], at: Frames): Id[] {
  const spans = (c: Clip) => at > c.start && at < clipEnd(c) && !isLocked(seq, c.trackId);
  const sel = seq.clips.filter((c) => selected.includes(c.id) && spans(c));
  const base = sel.length ? sel : seq.clips.filter(spans);
  const links = new Set(base.map((c) => c.linkId).filter(Boolean));
  return seq.clips.filter((c) => spans(c) && (base.includes(c) || (c.linkId && links.has(c.linkId)))).map((c) => c.id);
}

/** Deterministic pseudo-waveform heights (0..1) for an audio clip, seeded by asset id. */
export function waveform(assetId: Id, firstBar: number, count: number): number[] {
  let h = 2166136261;
  for (let i = 0; i < assetId.length; i++) h = Math.imul(h ^ assetId.charCodeAt(i), 16777619);
  const out: number[] = [];
  for (let i = 0; i < count; i++) {
    let x = Math.imul(h ^ (firstBar + i), 2654435761);
    x ^= x >>> 15;
    x = Math.imul(x, 2246822519);
    x ^= x >>> 13;
    const r = (x >>> 0) / 4294967295;
    const n = firstBar + i;
    const envelope = 0.55 + 0.35 * Math.sin(n / 7) * Math.sin(n / 23);
    out.push(Math.min(1, Math.max(0.12, envelope * (0.5 + r * 0.6))));
  }
  return out;
}
