import { clipName } from "../../domain/clips";
import { applyEdit, clipEnd, type EditOp } from "../../domain/edits";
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

const nameOf = (media: MediaAsset[], clip: Clip) => clipName(media, clip);

/** Snap targets: cut start, playhead and the edges of every clip not being dragged. */
export function snapTargets(seq: Sequence, media: MediaAsset[], exclude: Id[], playhead: Frames): SnapTarget[] {
  const out: SnapTarget[] = [
    { frame: playhead, label: "Snaps to playhead" },
    { frame: 0, label: "Snaps to start" },
  ];
  for (const c of seq.clips) {
    if (exclude.includes(c.id)) continue;
    const n = nameOf(media, c);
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

/** Bounds matching applyEdit's trim rules: an image has no end of its own. */
export function clampTrim(clip: Clip, edge: "start" | "end", delta: Frames, assetDuration: Frames): Frames {
  if (edge === "start") return Math.min(Math.max(delta, clip.still ? -clip.start : -clip.sourceIn, -clip.start), clip.duration - 1);
  return Math.min(Math.max(delta, 1 - clip.duration), clip.still ? Infinity : assetDuration - clip.sourceIn - clip.duration);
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

/*
 * Placement: where a picture or sound clip lands when it is inserted (drop,
 * Add from Source) or moved. Two clips never share a row over the same frames.
 *
 * For each clip, in order:
 *   1. the explicit target row, if it is free over the clip's range;
 *   2. otherwise the nearest free row of the same kind, searching up from the
 *      target for picture (V2, V3…) and down for sound (A2, A3…), then the
 *      other way for sound. Sound sent on from its target only goes to rows of
 *      the target's role: a voice among the music takes on the music's level
 *      and ducking. And only to those that are muted or not as the target is;
 *   3. otherwise a new row (above the top picture row, or below the last sound
 *      row) with the default role, or the target's and its mute for sound, up to
 *      MAX_ROWS_PER_KIND rows of that kind. At that limit sound takes any free row,
 *      one muted as the target is before others.
 * Locked rows are never a target. A picture and its linked sound are placed
 * independently by the same rule. Clips touching at an edge do not overlap.
 */

/** Most rows of one kind (picture or sound) a sequence may hold. Keeps the timeline readable and bounds auto-created rows. */
export const MAX_ROWS_PER_KIND = 8;

export type RowKind = "picture" | "sound";
export const rowKind = (t: Pick<Track, "role">): RowKind => (isAudioTrack(t) ? "sound" : "picture");
export const isPictureTrack = (t: Track) => !isAudioTrack(t);
export const fitsTrack = (t: Track, kind: MediaAsset["kind"]) => (kind === "audio" ? isAudioTrack(t) : isPictureTrack(t));
const kindLabel = (k: RowKind) => (k === "picture" ? "video" : "audio");

const overlaps = (c: Pick<Clip, "start" | "duration">, start: Frames, end: Frames) => c.start < end && c.start + c.duration > start;

export interface PlaceItem {
  /** Clip id for a move, or any unique key for an insert. */
  key: Id;
  kind: RowKind;
  start: Frames;
  end: Frames;
  /** Explicit target row; "new" asks for a new row; undefined starts from V1 (picture) or A1 (sound). */
  target?: Id | "new" | undefined;
}

export interface NewRow {
  track: Track;
  /** Display index at the time the row is added (rows are added in order). */
  index: number;
}

export type Placement =
  | { ok: true; rows: Record<Id, Id>; created: NewRow[]; tracks: Track[] }
  | { ok: false; reason: string };

/** The next row of `kind`: "V3" above the top picture row, "A2" below the last sound row. */
export function nextRow(tracks: Track[], kind: RowKind, role: Track["role"] = kind === "picture" ? "video" : "audio"): NewRow {
  const letter = kind === "picture" ? "V" : "A";
  const n = Math.max(0, ...tracks.filter((t) => rowKind(t) === kind).map((t) => Number(/^[VA](\d+)$/.exec(t.ref)?.[1] ?? 0))) + 1;
  const taken = new Set(tracks.map((t) => t.id));
  let id = `t-${letter.toLowerCase()}${n}`;
  for (let k = 2; taken.has(id); k++) id = `t-${letter.toLowerCase()}${n}-${k}`;
  const track: Track = { id, ref: `${letter}${n}`, role, initialRole: role, hidden: false, muted: false, locked: false, soloed: false, color: null };
  let index: number;
  if (kind === "picture") {
    const top = tracks.findIndex(isPictureTrack);
    index = top === -1 ? 0 : top;
  } else {
    let last = -1;
    tracks.forEach((t, i) => {
      if (isAudioTrack(t)) last = i;
    });
    index = last === -1 ? tracks.length : last + 1;
  }
  return { track, index };
}

/** Rows for `items`, ignoring the clips in `exclude` (the ones being moved). Pure: nothing is created until the ops are applied. */
export function planPlacement(seq: Sequence, items: PlaceItem[], exclude: Id[] = []): Placement {
  const busy = seq.clips.filter((c) => !exclude.includes(c.id)).map((c) => ({ trackId: c.trackId, start: c.start, duration: c.duration }));
  const tracks = [...seq.tracks];
  const created: NewRow[] = [];
  const rows: Record<Id, Id> = {};
  for (const item of items) {
    const fits = (t: Track) => rowKind(t) === item.kind;
    const free = (t: Track) => !t.locked && !busy.some((b) => b.trackId === t.id && overlaps(b, item.start, item.end));
    let chosen: Track | undefined;
    let from: Track | undefined;
    if (item.target !== "new") {
      if (item.target !== undefined) {
        from = tracks.find((t) => t.id === item.target);
        if (!from) return { ok: false, reason: "That track no longer exists." };
        if (!fits(from)) return { ok: false, reason: `${from.ref} holds ${item.kind === "picture" ? "sound" : "pictures"}, not ${item.kind === "picture" ? "pictures" : "sound"}.` };
        if (from.locked) return { ok: false, reason: `${from.ref} is locked.` };
      } else {
        // Default start: the lowest picture row (V1) or the top sound row (A1).
        const same = tracks.filter(fits);
        from = item.kind === "picture" ? same[same.length - 1] : same[0];
      }
      if (from && free(from)) chosen = from;
      else if (from) {
        const at = tracks.indexOf(from);
        const [above, below] = [tracks.slice(0, at).reverse(), tracks.slice(at + 1)];
        const role = item.kind === "sound" && item.target !== undefined ? from.role : null;
        // Neither silenced by the move, nor heard again.
        const same = from.muted;
        const near = item.kind === "picture" ? above : role === null ? below : [...below, ...above].filter((t) => t.role === role && t.muted === same);
        chosen = near.find((t) => fits(t) && free(t));
        if (!chosen && role !== null && tracks.filter(fits).length >= MAX_ROWS_PER_KIND) {
          const any = [...below, ...above].filter((t) => fits(t) && free(t));
          chosen = any.find((t) => t.muted === same) ?? any[0];
        }
      }
    }
    if (!chosen) {
      if (tracks.filter(fits).length >= MAX_ROWS_PER_KIND) {
        return { ok: false, reason: `No free ${kindLabel(item.kind)} track there, and ${MAX_ROWS_PER_KIND} ${kindLabel(item.kind)} tracks is the limit.` };
      }
      const as = item.kind === "sound" && item.target !== undefined ? from : undefined;
      const next = nextRow(tracks, item.kind, as?.role);
      const row = as?.muted ? { ...next, track: { ...next.track, muted: true } } : next;
      tracks.splice(row.index, 0, row.track);
      created.push(row);
      chosen = row.track;
    }
    rows[item.key] = chosen.id;
    busy.push({ trackId: chosen.id, start: item.start, duration: item.end - item.start });
  }
  return { ok: true, rows, created, tracks };
}

const addTrackOps = (created: NewRow[]): EditOp[] => created.map((r) => ({ type: "addTrack" as const, track: r.track, index: r.index }));
const asOne = (ops: EditOp[]): EditOp => (ops.length === 1 ? ops[0]! : { type: "batch", ops });

/** Where `asset` would land: keys "picture" and, for video with sound, "sound". */
export function planInsert(seq: Sequence, asset: MediaAsset, start: Frames, duration: Frames, target?: Id | "new"): Placement {
  const end = start + Math.max(1, duration);
  const items: PlaceItem[] =
    asset.kind === "audio"
      ? [{ key: "sound", kind: "sound", start, end, target }]
      : [
          { key: "picture", kind: "picture", start, end, target },
          ...(asset.kind === "video" && asset.hasAudio ? [{ key: "sound", kind: "sound" as const, start, end }] : []),
        ];
  return planPlacement(seq, items);
}

let seed = 0;
export const newClipId = () => `c-${Date.now().toString(36)}-${(seed++).toString(36)}`;

export type InsertResult = { ok: true; op: EditOp; clipIds: Id[]; placement: Extract<Placement, { ok: true }> } | { ok: false; reason: string };

/**
 * One undoable edit that adds `asset` at `start`: any new rows, the picture
 * (or sound) clip, and a linked sound clip when a video has audio.
 */
export function insertOps(seq: Sequence, asset: MediaAsset, start: Frames, sourceIn: Frames, duration: Frames, target?: Id | "new"): InsertResult {
  const placement = planInsert(seq, asset, start, duration, target);
  if (!placement.ok) return placement;
  const pictureRow = placement.rows.picture;
  const soundRow = placement.rows.sound;
  const linkId = pictureRow && soundRow ? `l-${newClipId()}` : undefined;
  // An image keeps its shape, as the engine places it (docs/pictures.md).
  const base = asset.kind === "image" ? { assetId: asset.id, start, sourceIn: 0, duration, still: true as const, framing: "fit" as const } : { assetId: asset.id, start, sourceIn, duration };
  const ops = addTrackOps(placement.created);
  const clipIds: Id[] = [];
  for (const trackId of [pictureRow, soundRow]) {
    if (!trackId) continue;
    const id = newClipId();
    clipIds.push(id);
    ops.push({ type: "insert", id, clip: { ...base, trackId, ...(linkId ? { linkId } : {}) } });
  }
  return { ok: true, op: asOne(ops), clipIds, placement };
}

export type PlaceAssetsResult = { ok: true; op: EditOp; clipIds: Id[]; end: Frames } | { ok: false; reason: string };

/**
 * Media dropped on the timeline, as one undoable edit: the assets back to back
 * from `start`, each placed by the normal rules (insertOps). The first goes to
 * `target`; the rest follow on the row the one before of the same kind landed
 * on, and a row of the other kind falls back to the default (V1 or A1). Each
 * is planned against the sequence as the ones before it leave it, so a batch
 * never stacks on itself. Refused as a whole, with the first reason, when any
 * asset can't be placed.
 */
export function placeAssetsOps(seq: Sequence, assets: MediaAsset[], start: Frames, target?: Id | "new"): PlaceAssetsResult {
  if (assets.length === 0) return { ok: false, reason: "Nothing to place." };
  const duration = (id: Id) => Math.max(1, assets.find((a) => a.id === id)?.duration ?? 1);
  const last: Partial<Record<RowKind, Id>> = {};
  const ops: EditOp[] = [];
  const clipIds: Id[] = [];
  let work = seq;
  let at = start;
  for (const [i, asset] of assets.entries()) {
    const kind: RowKind = asset.kind === "audio" ? "sound" : "picture";
    let to: Id | "new" | undefined = last[kind];
    if (to === undefined && target !== undefined) {
      if (i === 0) to = target;
      else if (target !== "new") {
        const t = work.tracks.find((x) => x.id === target);
        if (t && rowKind(t) === kind) to = target;
      }
    }
    const dur = Math.max(1, asset.duration);
    const r = insertOps(work, asset, at, 0, dur, to);
    if (!r.ok) return { ok: false, reason: assets.length > 1 ? `Can’t place ${asset.name}: ${r.reason}` : r.reason };
    const pictureRow = r.placement.rows.picture;
    const soundRow = r.placement.rows.sound;
    if (pictureRow) last.picture = pictureRow;
    if (soundRow && asset.kind === "audio") last.sound = soundRow;
    const flat = r.op.type === "batch" ? r.op.ops : [r.op];
    ops.push(...flat);
    clipIds.push(...r.clipIds);
    work = applyEdit(work, r.op, duration);
    at += dur;
  }
  return { ok: true, op: asOne(ops), clipIds, end: at };
}

export type MovePlan =
  | { ok: true; op: EditOp; delta: Frames; tracks: Record<Id, Id>; placement: Extract<Placement, { ok: true }>; changed: boolean }
  | { ok: false; reason: string };

/**
 * Move `clipIds` by `delta`. The dragged clip goes to `target` when it is a row
 * of its kind (a row of the other kind is ignored); every other moving clip,
 * including a linked partner, starts from its own row. Each is then redirected
 * by the placement rule, so a move never stacks or overwrites.
 *
 * That routing is for one clip or one linked group. A wider selection keeps
 * every clip on its row and ignores `target`: if any clip would land on a clip
 * that is not moving, the whole move is refused with a reason naming both
 * (from `media`).
 */
export function planMove(seq: Sequence, clipIds: Id[], delta: Frames, dragged?: { clipId: Id; target?: Id | "new" | undefined }, media: MediaAsset[] = []): MovePlan {
  const moving = seq.clips.filter((c) => clipIds.includes(c.id) && !isLocked(seq, c.trackId));
  if (moving.length === 0) return { ok: false, reason: "Nothing to move there." };
  const d = Math.max(delta, -Math.min(...moving.map((c) => c.start)));
  const kindOf = (c: Clip): RowKind => rowKind(seq.tracks.find((t) => t.id === c.trackId)!);
  const first = moving[0]!;
  const oneGroup = moving.every((c) => c.id === first.id || (c.linkId !== undefined && c.linkId === first.linkId));
  if (!oneGroup) {
    dragged = undefined;
    for (const c of d === 0 ? [] : moving) {
      const hit = seq.clips.find((o) => !moving.includes(o) && o.trackId === c.trackId && overlaps(o, c.start + d, clipEnd(c) + d));
      if (hit) return { ok: false, reason: `Can’t move: ${nameOf(media, c)} would overlap ${nameOf(media, hit)} on ${seq.tracks.find((t) => t.id === c.trackId)!.ref}.` };
    }
  }
  const order = [...moving].sort((a, b) => Number(b.id === dragged?.clipId) - Number(a.id === dragged?.clipId));
  const items: PlaceItem[] = order.map((c) => {
    let target: Id | "new" = c.trackId;
    if (c.id === dragged?.clipId && dragged.target !== undefined) {
      if (dragged.target === "new") target = "new";
      else {
        const t = seq.tracks.find((x) => x.id === dragged.target);
        if (t && rowKind(t) === kindOf(c)) target = t.id;
      }
    }
    return { key: c.id, kind: kindOf(c), start: c.start + d, end: clipEnd(c) + d, target };
  });
  const placement = planPlacement(seq, items, moving.map((c) => c.id));
  if (!placement.ok) return placement;
  const tracks: Record<Id, Id> = {};
  for (const c of moving) if (placement.rows[c.id] !== c.trackId) tracks[c.id] = placement.rows[c.id]!;
  const changed = d !== 0 || Object.keys(tracks).length > 0;
  const move: EditOp = { type: "move", clipIds: moving.map((c) => c.id), delta: d, ...(Object.keys(tracks).length ? { tracks } : {}) };
  return { ok: true, op: asOne([...addTrackOps(placement.created), move]), delta: d, tracks, placement, changed };
}

/** "Lands on V3 (new track) · sound on A2 (new track)" for the planned picture and sound rows (track ids). */
export function landingText(placement: Extract<Placement, { ok: true }>, rows: { picture?: Id | undefined; sound?: Id | undefined }): string {
  const isNew = (id: Id) => placement.created.some((r) => r.track.id === id);
  const ref = (id: Id) => {
    const t = placement.tracks.find((x) => x.id === id);
    return t ? `${t.ref}${isNew(id) ? " (new track)" : ""}` : "";
  };
  const { picture: pic, sound: snd } = rows;
  if (pic && snd) return `Lands on ${ref(pic)} · sound on ${ref(snd)}`;
  if (pic) return `Lands on ${ref(pic)}`;
  if (snd) return `Lands on ${ref(snd)}`;
  return "";
}

/** Plain consequence of placing picture on `trackId` over [start, end), ignoring the clips in `exclude`. */
export function placementConsequence(seq: Sequence, media: MediaAsset[], trackId: Id, start: Frames, end: Frames, exclude: Id[] = []): string | null {
  const clips = seq.clips.filter((c) => !exclude.includes(c.id));
  const idx = seq.tracks.findIndex((t) => t.id === trackId);
  const track = seq.tracks[idx];
  if (!track) return null;
  const same = clips.find((c) => c.trackId === trackId && overlaps(c, start, end));
  if (same) return `Covers part of ${nameOf(media, same)} on ${track.ref}.`;
  if (!isPictureTrack(track)) return null;
  for (const t of seq.tracks.slice(idx + 1)) {
    if (!isPictureTrack(t) || t.hidden) continue;
    const under = clips.find((c) => c.trackId === t.id && overlaps(c, start, end));
    if (!under) continue;
    const name = nameOf(media, under);
    const sound = clips.some(
      (c) => c.id !== under.id && c.linkId && c.linkId === under.linkId && !seq.tracks.find((x) => x.id === c.trackId)?.muted,
    );
    return `Shows over ${name}.${sound ? " Its sound keeps playing." : ""}`;
  }
  return null;
}

export interface SplitPlan {
  /** Clips to cut at the playhead. */
  ids: Id[];
  /** Locked tracks holding clips that would otherwise have been cut. */
  skipped: Track[];
  /** Why nothing is cut, when `ids` is empty. */
  reason: string | null;
}

/**
 * What a split at `at` cuts: the selected clips under the playhead plus their
 * linked partners. A selection that is not under the playhead cuts nothing;
 * it never falls back to other clips. With nothing selected, every clip under
 * the playhead is cut. Clips on locked tracks are skipped and reported.
 */
export function splitPlan(seq: Sequence, selected: Id[], at: Frames): SplitPlan {
  const inside = (c: Clip) => at > c.start && at < clipEnd(c);
  const base = selected.length ? seq.clips.filter((c) => selected.includes(c.id) && inside(c)) : seq.clips.filter(inside);
  if (base.length === 0) {
    return { ids: [], skipped: [], reason: selected.length ? "Nothing selected is under the playhead." : "Nothing is under the playhead." };
  }
  const links = new Set(base.map((c) => c.linkId).filter(Boolean));
  const cut = seq.clips.filter((c) => inside(c) && (base.includes(c) || (c.linkId && links.has(c.linkId))));
  const ids = cut.filter((c) => !isLocked(seq, c.trackId)).map((c) => c.id);
  const skipped = seq.tracks.filter((t) => t.locked && cut.some((c) => c.trackId === t.id));
  const refs = skipped.map((t) => t.ref).join(" and ");
  const reason = ids.length ? null : `${refs} ${skipped.length === 1 ? "is" : "are"} locked.`;
  return { ids, skipped, reason };
}

/** Clip ids a split at `at` cuts (see splitPlan). */
export const splitTargets = (seq: Sequence, selected: Id[], at: Frames): Id[] => splitPlan(seq, selected, at).ids;

export type RippleKind = "start" | "end" | "delete";
export type RipplePlan = { ok: true; op: EditOp; ids: Id[]; join: Frames } | { ok: false; reason: string };

/**
 * A ripple as one undoable batch of trim, delete and move ops (13E; the engine has no ripple of its own).
 *
 * - "start" (Q) and "end" (W) trim the clip under the playhead to it: the selected clips under the playhead
 *   or, with nothing selected, every clip under it on an unlocked track, plus their linked partners.
 * - "delete" (Shift+Delete) removes the selected clips and their partners.
 *
 * Each trim or delete leaves a gap; everything after it on that track moves up to close it. A track holding a
 * linked partner of a clip that moves closes the same gaps, so links stay in sync. A ripple that would touch a
 * locked track, or cut into a clip in such a gap, is refused whole: never a partial one. `join` is where the
 * playhead goes: the edit point once the gap is closed.
 */
export function ripplePlan(seq: Sequence, kind: RippleKind, at: Frames, selected: Id[], media: MediaAsset[] = []): RipplePlan {
  const inside = (c: Clip) => at > c.start && at < clipEnd(c);
  const trackOf = (c: Clip) => seq.tracks.find((t) => t.id === c.trackId);
  const partners = (base: Clip[]) => {
    const links = new Set(base.map((c) => c.linkId).filter(Boolean));
    return seq.clips.filter((c) => base.includes(c) || (c.linkId && links.has(c.linkId)));
  };
  let targets: Clip[];
  if (kind === "delete") {
    targets = partners(seq.clips.filter((c) => selected.includes(c.id)));
    if (targets.length === 0) return { ok: false, reason: "Select the clips to ripple delete." };
  } else {
    const base = selected.length ? seq.clips.filter((c) => selected.includes(c.id) && inside(c)) : seq.clips.filter((c) => inside(c) && !trackOf(c)?.locked);
    if (base.length === 0) return { ok: false, reason: selected.length ? "Nothing selected is under the playhead." : "Nothing is under the playhead." };
    targets = partners(base).filter(inside);
  }
  const isTarget = (c: Clip) => targets.includes(c);

  // The gaps each track closes, as [from, to) ranges of the timeline as it is now.
  const gaps = new Map<Id, [Frames, Frames][]>();
  const addGap = (trackId: Id, gap: [Frames, Frames]) => gaps.set(trackId, [...(gaps.get(trackId) ?? []), gap]);
  for (const c of targets) addGap(c.trackId, kind === "delete" ? [c.start, clipEnd(c)] : kind === "start" ? [c.start, at] : [at, clipEnd(c)]);
  // Where a clip starts once trimmed: a Q-trimmed clip starts at the playhead, at the end of its gap.
  const startOf = (c: Clip) => (kind === "start" && isTarget(c) ? at : c.start);
  const shiftOf = (c: Clip) => -(gaps.get(c.trackId) ?? []).filter(([, to]) => to <= startOf(c)).reduce((n, [from, to]) => n + to - from, 0);
  const shifted = () => seq.clips.filter((c) => !(kind === "delete" && isTarget(c)) && shiftOf(c) !== 0);
  // A linked partner's track closes the same gaps (repeat: its own partners may sit on yet another track).
  for (let grew = true; grew; ) {
    grew = false;
    for (const c of shifted()) {
      for (const y of seq.clips) {
        if (!c.linkId || y.linkId !== c.linkId || gaps.has(y.trackId)) continue;
        gaps.set(y.trackId, [...gaps.get(c.trackId)!]);
        grew = true;
      }
    }
  }

  const name = (c: Clip) => clipName(media, c);
  const moved = shifted();
  const touched = [...targets, ...moved];
  const locked = seq.tracks.filter((t) => t.locked && touched.some((c) => c.trackId === t.id));
  if (locked.length) return { ok: false, reason: `${locked.map((t) => t.ref).join(" and ")} ${locked.length === 1 ? "is" : "are"} locked, so nothing was rippled.` };
  for (const [trackId, ranges] of gaps) {
    const hit = seq.clips.find((c) => c.trackId === trackId && !isTarget(c) && ranges.some(([from, to]) => c.start < to && clipEnd(c) > from));
    if (hit) return { ok: false, reason: `That would cut into ${name(hit)} on ${trackOf(hit)?.ref}, so nothing was rippled.` };
  }
  // Linked clips stay in sync: every clip of a link moves against its source (start - sourceIn) by the same amount.
  const drift = (c: Clip) => (kind === "end" && isTarget(c) ? 0 : shiftOf(c));
  for (const c of touched) {
    const off = c.linkId && seq.clips.find((x) => x.linkId === c.linkId && !(kind === "delete" && isTarget(x)) && drift(x) !== drift(c));
    if (off && !(kind === "delete" && isTarget(c))) return { ok: false, reason: `That would put ${name(c)} out of sync with its linked clip on ${trackOf(off)?.ref}, so nothing was rippled.` };
  }

  const ops: EditOp[] = [];
  if (kind === "delete") ops.push({ type: "delete", clipIds: targets.map((c) => c.id) });
  else for (const c of targets) ops.push({ type: "trim", clipId: c.id, edge: kind, delta: kind === "start" ? at - c.start : at - clipEnd(c) });
  // Front first, so no clip lands on one still to move.
  for (const c of [...moved].sort((a, b) => a.start - b.start)) ops.push({ type: "move", clipIds: [c.id], delta: shiftOf(c) });
  const join = kind === "end" ? at : Math.min(...targets.map((c) => c.start));
  return { ok: true, op: { type: "batch", ops }, ids: targets.map((c) => c.id), join };
}
