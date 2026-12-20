import type { Clip, Frames, Id, Sequence, Track } from "./types";

/**
 * Manual edit operations a client can request. The engine is the authority;
 * the fixture adapter applies them with these pure functions so the UI can be
 * exercised before the SDK exists. Every op is invertible by restoring the
 * previous sequence, which is how the store implements undo locally.
 */
export type EditOp =
  | { type: "move"; clipIds: Id[]; delta: Frames; trackId?: Id }
  | { type: "trim"; clipId: Id; edge: "start" | "end"; delta: Frames }
  | { type: "split"; clipIds: Id[]; at: Frames }
  | { type: "delete"; clipIds: Id[] }
  | { type: "insert"; clip: Omit<Clip, "id">; id: Id }
  | { type: "track"; trackId: Id; patch: Partial<Pick<Track, "hidden" | "muted" | "locked" | "soloed" | "role" | "color">> }
  /** Several ops committed as one undoable step (e.g. picture + its linked sound). */
  | { type: "batch"; ops: EditOp[] };

export const clipEnd = (c: Clip): Frames => c.start + c.duration;

export function sequenceDuration(seq: Sequence): Frames {
  return seq.clips.reduce((max, c) => Math.max(max, clipEnd(c)), 0);
}

/** Expand a set of clip ids to include clips linked to them. */
export function withLinked(seq: Sequence, ids: Id[]): Id[] {
  const links = new Set(seq.clips.filter((c) => ids.includes(c.id) && c.linkId).map((c) => c.linkId));
  return seq.clips.filter((c) => ids.includes(c.id) || (c.linkId && links.has(c.linkId))).map((c) => c.id);
}

const isLocked = (seq: Sequence, trackId: Id) => seq.tracks.find((t) => t.id === trackId)?.locked ?? false;

export function applyEdit(seq: Sequence, op: EditOp, assetDuration: (assetId: Id) => Frames): Sequence {
  switch (op.type) {
    case "move": {
      const ids = new Set(op.clipIds);
      const moving = seq.clips.filter((c) => ids.has(c.id) && !isLocked(seq, c.trackId));
      if (moving.length === 0) return seq;
      const minStart = Math.min(...moving.map((c) => c.start));
      const delta = Math.max(op.delta, -minStart);
      return {
        ...seq,
        clips: seq.clips.map((c) =>
          moving.includes(c)
            ? { ...c, start: c.start + delta, ...(op.trackId && moving.length === 1 ? { trackId: op.trackId } : {}) }
            : c,
        ),
      };
    }
    case "trim": {
      return {
        ...seq,
        clips: seq.clips.map((c) => {
          if (c.id !== op.clipId || isLocked(seq, c.trackId)) return c;
          const srcLen = assetDuration(c.assetId);
          if (op.edge === "start") {
            // Moving the in point: bounded by source start, timeline 0 and a 1-frame minimum.
            const d = Math.min(Math.max(op.delta, -c.sourceIn, -c.start), c.duration - 1);
            return { ...c, start: c.start + d, sourceIn: c.sourceIn + d, duration: c.duration - d };
          }
          const d = Math.min(Math.max(op.delta, 1 - c.duration), srcLen - c.sourceIn - c.duration);
          return { ...c, duration: c.duration + d };
        }),
      };
    }
    case "split": {
      const out: Clip[] = [];
      for (const c of seq.clips) {
        if (op.clipIds.includes(c.id) && !isLocked(seq, c.trackId) && op.at > c.start && op.at < clipEnd(c)) {
          const left = op.at - c.start;
          out.push({ ...c, duration: left });
          out.push({
            ...c,
            id: `${c.id}~${op.at}`,
            start: op.at,
            sourceIn: c.sourceIn + left,
            duration: c.duration - left,
            ...(c.linkId ? { linkId: `${c.linkId}~${op.at}` } : {}),
          });
        } else out.push(c);
      }
      return { ...seq, clips: out };
    }
    case "delete": {
      const ids = new Set(op.clipIds);
      return { ...seq, clips: seq.clips.filter((c) => !ids.has(c.id) || isLocked(seq, c.trackId)) };
    }
    case "insert":
      return { ...seq, clips: [...seq.clips, { ...op.clip, id: op.id }] };
    case "batch":
      return op.ops.reduce((acc, o) => applyEdit(acc, o, assetDuration), seq);
    case "track":
      return { ...seq, tracks: seq.tracks.map((t) => (t.id === op.trackId ? { ...t, ...op.patch } : t)) };
  }
}

/** Nearest snap target (clip edges, 0, playhead) within `threshold` frames. */
export function snapFrame(seq: Sequence, frame: Frames, threshold: Frames, exclude: Id[], extra: Frames[] = []): Frames {
  const targets = [0, ...extra];
  for (const c of seq.clips) if (!exclude.includes(c.id)) targets.push(c.start, clipEnd(c));
  let best = frame;
  let bestDist = threshold + 1;
  for (const t of targets) {
    const d = Math.abs(t - frame);
    if (d < bestDist) {
      best = t;
      bestDist = d;
    }
  }
  return bestDist <= threshold ? best : frame;
}

/** A track is audible unless muted, or another track is soloed and it isn't. */
export function isAudible(seq: Sequence, trackId: Id): boolean {
  const t = seq.tracks.find((x) => x.id === trackId);
  if (!t || t.muted) return false;
  const anySolo = seq.tracks.some((x) => x.soloed);
  return !anySolo || t.soloed;
}

/** Clips under a timeline frame, topmost visible video first. */
export function clipsAt(seq: Sequence, frame: Frames): Clip[] {
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  return seq.clips
    .filter((c) => frame >= c.start && frame < clipEnd(c))
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0));
}
