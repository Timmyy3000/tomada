import { groupChange, groupsAfter, layersAfter, type LayerAct } from "./layerEdits";
import { flagged, ownState, withGroups, within as inGroup } from "./layers";
import { applyEffectOp, effectsOf } from "./effects";
import { clearKeyframes, editValue, effectOfTarget, keyframeAt, moveKeyframe, patchClip, radiusTarget, removeKeyframe, resetSection, setKeyframe, shiftKeyframes, type ClipPatch } from "./properties";
import type { LevelChange } from "./mix";
import { carried, movedMoments } from "./moments";
import { applyPartOp, layersOnly, layerTargets, markParts, type PartOp } from "./parts";
import { applyHold, applySpeed, goingOn, holds, room, type HoldOp, type SpeedOp } from "./speed";
import type { SceneMaking } from "./sceneEdits";
import { planScene, type SceneOp } from "./scenes";
import { settleTransitions, transitionProblem, transitionsOf } from "./transitions";
import type { CaptionStyle, CaptionTrack, Clip, Ease, Effect, KeyTarget, KeyValue, Transition, FrameSettings, Frames, Id, Sequence, Track } from "./types";
import { applyCaptionOp } from "./captions";

/**
 * Manual edit operations a client can request. The engine is the authority;
 * the fixture adapter applies them with these pure functions so the UI can be
 * exercised before the SDK exists. Every op is invertible by restoring the
 * previous sequence, which is how the store implements undo locally.
 */
export type EditOp =
  /**
   * Shift clips in time by `delta` and, per clip, onto another row. `tracks`
   * maps a clip id to its new track id; clips not listed keep their row. The
   * UI only sends targets that are free and unlocked (see planPlacement), so
   * nothing is ever stacked or overwritten.
   */
  | { type: "move"; clipIds: Id[]; delta: Frames; tracks?: Record<Id, Id> }
  | { type: "trim"; clipId: Id; edge: "start" | "end"; delta: Frames }
  | { type: "split"; clipIds: Id[]; at: Frames }
  | { type: "delete"; clipIds: Id[] }
  | { type: "insert"; clip: Omit<Clip, "id">; id: Id }
  | { type: "track"; trackId: Id; patch: Partial<Pick<Track, "hidden" | "muted" | "locked" | "soloed" | "role" | "color" | "gainDb">> }
  /** The master fader in dB. */
  | { type: "master"; gainDb: number }
  /** 10D: a sound clip's whole-clip gain in dB (engine set_clip_gain). */
  | { type: "clipGain"; clipId: Id; gainDb: number }
  /** 10D: replace the level change with `change.id` on a sound clip's own clock, in seconds (engine set_gain). */
  | { type: "levelChange"; clipId: Id; change: LevelChange & { id: string } }
  /** Change clip properties (demo-only; see domain/properties.ts). Locked tracks are skipped. */
  | { type: "props"; clipIds: Id[]; patch: ClipPatch }
  /** Type a value: sets a keyframe at `frame` when the property is animated, else the stored value. Position takes one `axis`. */
  | { type: "value"; clipIds: Id[]; target: KeyTarget; value: number; axis?: "x" | "y"; frame: Frames }
  /**
   * Add or replace (value and incoming ease) or remove a keyframe, as set_keyframe and remove_keyframe; `target` is the
   * contract's tagged property and `at` clip time in frames.
   */
  | { type: "keyframe"; clipId: Id; target: KeyTarget; at: Frames; set?: { value: KeyValue; ease?: Ease }; remove?: true }
  /** Retime a key, keeping its value and ease (17H, move_keyframe); one per completed drag. */
  | { type: "moveKeyframe"; clipId: Id; target: KeyTarget; from: Frames; to: Frames }
  /** Remove every key of a property (clear_keyframes): the first op of a confirmed "Replace N keyframes?" (17E). */
  | { type: "clearKeyframes"; clipId: Id; target: KeyTarget }
  | { type: "reset"; clipIds: Id[]; section: "transform" | "sound" | "text" }
  /** Effects (17A/B), one-to-one with the contract's add_effect / update_effect / remove_effect. */
  | { type: "addEffect"; clipId: Id; effect: Effect; index?: number }
  | { type: "updateEffect"; clipId: Id; id: Id; patch: { radius?: number; bypass?: boolean; index?: number } }
  | { type: "removeEffect"; clipId: Id; id: Id }
  /** Transitions (17C/D/I), one-to-one with add_transition / update_transition / remove_transition. */
  | { type: "addTransition"; transition: Transition }
  | { type: "updateTransition"; id: Id; patch: { before?: Frames; after?: Frames } }
  | { type: "removeTransition"; id: Id }
  | { type: "frame"; patch: Partial<FrameSettings> }
  /** Captions (18): make or replace the CC track whole, or remove it with null. */
  | { type: "setCaptions"; captions: CaptionTrack | null }
  /** A caption's text; its times and the footage stay. */
  | { type: "cueText"; cueId: Id; text: string }
  /** A caption's edges, each optional. */
  /** `by`: it only moves, by as many frames, and keeps its exact length and place between them. */
  | { type: "cueTime"; cueId: Id; start?: Frames; end?: Frames; by?: Frames }
  /** Delete a caption: it leaves a gap. */
  | { type: "removeCue"; cueId: Id }
  /** All captions' style, or one caption's override with `cueId`. Null resets that scope. */
  | { type: "captionStyle"; cueId?: Id; patch: Partial<CaptionStyle> | null }
  /** The CC track's eye and lock. */
  | { type: "captionTrack"; patch: { hidden?: boolean; locked?: boolean } }
  /** The eye and lock of text and graphics layers: a word's, or of whole `groups` of the project, by path. */
  | { type: "layerState"; ids: Id[]; groups?: string[]; patch: { hidden?: boolean; locked?: boolean } }
  /** Text and graphics changed by hand (domain/layerEdits.ts). Worked out from the layers as they are when it is applied. */
  | { type: "layers"; ids: Id[]; /** All of this group of the project, as one. */ group?: string | undefined; act: LayerAct }
  | { type: "removeLayers"; ids: Id[]; group?: string | undefined }
  /** Names of times put at another time, with all that hangs on them (domain/moments.ts). */
  | { type: "moveMoments"; ids: Id[]; at: Frames }
  /** Project settings (engine 0.24): null clears the title or the target. Nothing is trimmed or padded. */
  | { type: "settings"; patch: SettingsPatch }
  /**
   * Add a row. `index` is its position in the top-to-bottom display order at
   * the time it is applied; the id and ref ("V3", "A2") are chosen by the
   * client so the ops that follow can target it. Adding an id that already
   * exists changes nothing.
   */
  | { type: "addTrack"; track: Track; index: number }
  /**
   * Delete a row and every clip on it, as one undoable step. Clips on other
   * rows that were linked to them keep their place and lose the link. A locked
   * row, or the last picture or sound row, is left alone (see removeTrackBlocked).
   */
  | { type: "removeTrack"; trackId: Id }
  /**
   * Move a row among the rows of its kind (picture or sound), as a list is reordered (22H): it takes the place
   * of `to`, and the rows between shift one toward where it was. Clips, links and timing go with their rows.
   * Refs stay positional (V1 is the bottom picture row, A1 the top sound row), as the engine numbers them.
   */
  | { type: "moveTrack"; trackId: Id; to: Id }
  /** A picture and its sound belong together from here on, or each goes by itself. Neither moves. */
  | { type: "link"; clipIds: Id[]; linked: boolean }
  /** What a clip plays of its file, with what it is linked with, in another time, or the other way. `push`: later clips move along. */
  | SpeedOp
  /** The frame at `at` stands still for so long: picture and sound behind it wait. */
  | HoldOp
  /** A part of the film as one: made, named, moved, hidden, locked, taken apart or removed (domain/parts.ts). */
  | PartOp
  /** A scene of the film: made, named, or given the place it needs (domain/scenes.ts). */
  | SceneOp
  /** Scenes made of a selection, taken apart, or brought in from another project (domain/sceneEdits.ts). Only a client can do them: they change what is in a scene too. */
  | SceneMaking
  /** Several ops committed as one undoable step (e.g. new rows + picture + its linked sound). */
  | { type: "batch"; ops: EditOp[] };

export interface SettingsPatch {
  title?: string | null;
  width?: number;
  height?: number;
  /** Exact frame rate: "30", "30000/1001". */
  rate?: string;
  audioRate?: number;
  /** Seconds. */
  target?: number | null;
}

/** "30000/1001" or "30" as a number. */
export const rateValue = (rate: string): number => {
  const [n, d = "1"] = rate.split("/");
  return Number(n) / Number(d);
};

export const clipEnd = (c: Clip): Frames => c.start + c.duration;

const SOUND_ROLES: Track["role"][] = ["audio", "dialogue", "voiceover", "music", "effects"];
const isSoundTrack = (t: Track) => SOUND_ROLES.includes(t.role);

/** Why a row can't be deleted in any client, or null. A timeline keeps at least one picture and one sound row. */
export function removeTrackBlocked(seq: Sequence, trackId: Id): string | null {
  const t = seq.tracks.find((x) => x.id === trackId);
  if (!t) return "That track isn’t in the project any more.";
  if (t.locked) return `${t.ref} is locked. Unlock it to delete it.`;
  const sound = isSoundTrack(t);
  if (seq.tracks.filter((x) => isSoundTrack(x) === sound).length === 1) {
    return `A timeline keeps at least one ${sound ? "sound" : "picture"} track.`;
  }
  return null;
}

/** Where the timeline ends, as the engine has it: with its last clip or its last timed layer. A film can be graphics alone. */
export function sequenceDuration(seq: Sequence): Frames {
  const end = seq.clips.reduce((max, c) => Math.max(max, clipEnd(c)), seq.graphicsEnd ?? 0);
  // Known only of what the engine has: an edit on its way that makes the picture longer counts at once.
  if (seq.pictureEnd === undefined || end !== seq.pictureEnd + 1) return end;
  const sounds = new Set(seq.tracks.filter(isSoundTrack).map((t) => t.id));
  return seq.clips.some((c) => clipEnd(c) === end && !sounds.has(c.trackId)) || seq.graphicsEnd === end ? end : seq.pictureEnd;
}

/** Expand a set of clip ids to include clips linked to them. */
export function withLinked(seq: Sequence, ids: Id[]): Id[] {
  const links = new Set(seq.clips.filter((c) => ids.includes(c.id) && c.linkId).map((c) => c.linkId));
  return seq.clips.filter((c) => ids.includes(c.id) || (c.linkId && links.has(c.linkId))).map((c) => c.id);
}

const isLocked = (seq: Sequence, trackId: Id) => seq.tracks.find((t) => t.id === trackId)?.locked ?? false;

/** Set a clip's effect stack; an empty one leaves no `effects` key. */
function withEffects(c: Clip, effects: Effect[]): Clip {
  const { effects: _old, ...rest } = c;
  return effects.length ? { ...rest, effects } : rest;
}

/** Set (or drop, when undefined) a clip's keyframes. */
function withKeys(c: Clip, keyframes: Clip["keyframes"]): Clip {
  const { keyframes: _old, ...rest } = c;
  return keyframes ? { ...rest, keyframes } : rest;
}

function mapClips(seq: Sequence, ids: Id[], f: (c: Clip) => Clip): Sequence {
  const set = new Set(ids);
  return { ...seq, clips: seq.clips.map((c) => (set.has(c.id) && !isLocked(seq, c.trackId) ? f(c) : c)) };
}

/** The sequence after one edit; transitions whose clips no longer meet go with it (settleTransitions). */
export function applyEdit(seq: Sequence, op: EditOp, assetDuration: (assetId: Id) => Frames): Sequence {
  return markParts(settleTransitions(applyOp(seq, op, assetDuration)));
}

function applyOp(seq: Sequence, op: EditOp, assetDuration: (assetId: Id) => Frames): Sequence {
  switch (op.type) {
    case "addTransition":
    case "updateTransition":
    case "removeTransition":
      return applyTransitionOp(seq, op);
    case "setCaptions":
    case "cueText":
    case "cueTime":
    case "removeCue":
    case "captionStyle":
    case "captionTrack":
      return applyCaptionOp(seq, op);
    case "layers":
    {
      const group = layersOnly(seq, op.group);
      if (group !== undefined && op.act.do === "letGo") {
        const groups = (seq.layerGroups ?? []).map(({ holds, ...g }) => (g.path === group || !holds ? g : { ...g, holds }));
        return { ...seq, layerGroups: groups, layers: withGroups(seq.layers ?? [], groups) };
      }
      const change = group === undefined ? null : groupChange(seq, group, op.act);
      const layers = layersAfter(seq, op.ids, op.act, group);
      return { ...seq, layers, ...(change && change !== "nothing" && seq.layerGroups ? { layerGroups: groupsAfter(seq.layerGroups, group!, change) } : {}) };
    }
    case "removeLayers": {
      const { layers, ...rest } = seq;
      const group = layersOnly(seq, op.group);
      const left = layers?.filter((l) => !op.ids.includes(l.id) && !(group !== undefined && inGroup(l.group, group)));
      const groups = group === undefined ? rest.layerGroups : rest.layerGroups?.filter((g) => !inGroup(g.path, group));
      return { ...rest, ...(groups ? { layerGroups: groups } : {}), ...(left?.length ? { layers: left } : {}) };
    }
    case "moveMoments": {
      if (!seq.moments) return seq;
      // ponytail: only the layers that start or end on one; the engine moves every key that hangs on it too.
      const by = new Map(seq.moments.filter((m) => op.ids.includes(m.id)).map((m) => [m.id, op.at - m.at]));
      const layers = seq.layers?.map((l) => [...by].reduce((now, [id, later]) => carried(now, [id], op.at, later), l));
      return { ...seq, moments: movedMoments(seq.moments, op.ids, op.at), ...(layers ? { layers } : {}) };
    }
    case "layerState": {
      if (!seq.layers) return seq;
      const { onGroups, onLayers } = flagged(seq.layers, seq.layerGroups ?? [], layerTargets(seq, op), op.patch);
      const now = new Map((seq.layerGroups ?? []).map((g) => [g.path, g]));
      for (const [path, patch] of onGroups) {
        const { hidden, locked, ...rest } = { ...(now.get(path) ?? { path }), ...patch };
        now.set(path, { ...rest, ...(hidden ? { hidden } : {}), ...(locked ? { locked } : {}) });
      }
      const groups = [...now.values()];
      const layers = seq.layers.map((l) => (onLayers.has(l.id) ? { ...l, held: undefined, hidden: ownState(l, "hidden"), locked: ownState(l, "locked"), ...onLayers.get(l.id) } : l));
      return { ...seq, layers: withGroups(layers as typeof seq.layers, groups), ...(groups.length ? { layerGroups: groups } : {}) };
    }
    case "move": {
      const ids = new Set(op.clipIds);
      const moving = seq.clips.filter((c) => ids.has(c.id) && !isLocked(seq, c.trackId));
      if (moving.length === 0) return seq;
      const minStart = Math.min(...moving.map((c) => c.start));
      const delta = Math.max(op.delta, -minStart);
      // A target row that is missing or locked is ignored: the clip keeps its row.
      const rowFor = (c: Clip) => {
        const to = op.tracks?.[c.id];
        return to && seq.tracks.some((t) => t.id === to && !t.locked) ? to : c.trackId;
      };
      return {
        ...seq,
        clips: seq.clips.map((c) => (moving.includes(c) ? { ...c, start: c.start + delta, trackId: rowFor(c) } : c)),
      };
    }
    case "trim": {
      return {
        ...seq,
        clips: seq.clips.map((c) => {
          if (c.id !== op.clipId || isLocked(seq, c.trackId)) return c;
          // An image goes on for as long as it is wanted, on either side.
          const free = room(c, assetDuration(c.assetId));
          if (op.edge === "start") {
            // Moving the in point: bounded by source start, timeline 0 and a 1-frame minimum.
            const d = Math.min(Math.max(op.delta, -free.start, -c.start), c.duration - 1);
            return withKeys({ ...c, start: c.start + d, ...(c.still ? { sourceIn: 0 } : goingOn(c, d)), duration: c.duration - d }, shiftKeyframes(c, d));
          }
          const d = Math.min(Math.max(op.delta, 1 - c.duration), free.end);
          return { ...c, duration: c.duration + d };
        }),
      };
    }
    case "split": {
      // New ids must be unique even when the same frame is split again later.
      const taken = new Set(seq.clips.map((c) => c.id));
      const takenLinks = new Set(seq.clips.flatMap((c) => (c.linkId ? [c.linkId] : [])));
      const fresh = (base: string, used: Set<string>) => {
        let id = base;
        for (let n = 2; used.has(id); n++) id = `${base}.${n}`;
        used.add(id);
        return id;
      };
      // Linked partners split together keep sharing one new link id.
      const newLinks = new Map<string, string>();
      const out: Clip[] = [];
      for (const c of seq.clips) {
        if (op.clipIds.includes(c.id) && !isLocked(seq, c.trackId) && op.at > c.start && op.at < clipEnd(c)) {
          const left = op.at - c.start;
          out.push({ ...c, duration: left });
          let linkId: string | undefined;
          if (c.linkId) {
            linkId = newLinks.get(c.linkId);
            if (!linkId) newLinks.set(c.linkId, (linkId = fresh(`${c.linkId}~${op.at}`, takenLinks)));
          }
          out.push(
            withKeys(
              {
                ...c,
                id: fresh(`${c.id}~${op.at}`, taken),
                start: op.at,
                ...(c.still ? { sourceIn: 0 } : goingOn(c, left)),
                duration: c.duration - left,
                ...(linkId ? { linkId } : {}),
              },
              shiftKeyframes(c, left),
            ),
          );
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
    case "group":
    case "renameGroup":
    case "moveGroup":
    case "groupState":
    case "removeGroup":
      return applyPartOp(seq, op);
    case "makeScene":
    case "apartScene":
    case "importScenes":
      throw new Error("A client makes scenes of what is there, and takes them apart.");
    case "fitScene":
    case "addScene":
    case "nameScene":
    case "sceneSound": {
      const { film, problem } = planScene(seq, op);
      if (problem) throw new Error(problem);
      return film;
    }
    case "speed":
      return applySpeed(seq, op);
    case "hold": {
      const c = seq.clips.find((x) => x.id === op.clipId);
      if (!c || c.still || holds(c)) return seq;
      return applyHold(applyOp(seq, { type: "split", clipIds: withLinked(seq, [c.id]), at: op.at }, assetDuration), op, `${c.id}~hold${op.at}`);
    }
    case "link": {
      const linkId = `l-${op.clipIds.join("+")}`;
      return {
        ...seq,
        clips: seq.clips.map((c) => {
          if (!op.clipIds.includes(c.id)) return c;
          const { linkId: _was, ...rest } = c;
          return op.linked ? { ...rest, linkId } : rest;
        }),
      };
    }
    case "addTrack": {
      if (seq.tracks.some((t) => t.id === op.track.id)) return seq;
      const tracks = [...seq.tracks];
      tracks.splice(Math.max(0, Math.min(op.index, tracks.length)), 0, op.track);
      return { ...seq, tracks };
    }
    case "removeTrack": {
      if (removeTrackBlocked(seq, op.trackId)) return seq;
      const gone = seq.clips.filter((c) => c.trackId === op.trackId);
      const links = new Set(gone.map((c) => c.linkId).filter((l): l is Id => !!l));
      const clips = seq.clips
        .filter((c) => c.trackId !== op.trackId)
        .map((c) => {
          if (!c.linkId || !links.has(c.linkId)) return c;
          const { linkId: _unlinked, ...rest } = c;
          return rest;
        });
      return { ...seq, tracks: seq.tracks.filter((t) => t.id !== op.trackId), clips };
    }
    case "moveTrack": {
      const from = seq.tracks.findIndex((t) => t.id === op.trackId);
      const at = seq.tracks.findIndex((t) => t.id === op.to);
      const kind = (i: number) => seq.tracks[i]!.ref[0];
      if (from < 0 || at < 0 || from === at || kind(from) !== kind(at)) return seq;
      const tracks = [...seq.tracks];
      tracks.splice(at, 0, tracks.splice(from, 1)[0]!);
      return { ...seq, tracks: renumberRefs(tracks) };
    }
    case "batch":
      return op.ops.reduce((acc, o) => applyOp(acc, o, assetDuration), seq);
    case "track":
      return { ...seq, tracks: seq.tracks.map((t) => (t.id === op.trackId ? { ...t, ...op.patch } : t)) };
    case "master":
      return { ...seq, masterGainDb: op.gainDb };
    case "clipGain":
      return {
        ...seq,
        clips: seq.clips.map((c) =>
          c.id !== op.clipId ? c : c.levels ? { ...c, levels: { ...c.levels, gainDb: op.gainDb } } : { ...c, sound: { ...c.sound, volumeDb: op.gainDb } },
        ),
      };
    case "levelChange":
      return {
        ...seq,
        clips: seq.clips.map((c) => {
          if (c.id !== op.clipId) return c;
          // A demo clip gets levels in the engine's terms; its sound settings carry over.
          const lv = c.levels ?? { gains: [], fadeIn: (c.sound?.fadeIn ?? 0) / seq.fps, fadeOut: (c.sound?.fadeOut ?? 0) / seq.fps, gainDb: c.sound?.volumeDb ?? 0 };
          const gains = [...lv.gains.filter((g) => g.id !== op.change.id), op.change].sort((a, b) => a.offset - b.offset);
          return { ...c, levels: { ...lv, gains } };
        }),
      };
    case "props":
      return mapClips(seq, op.clipIds, (c) => patchClip(c, op.patch));
    case "addEffect":
    case "updateEffect":
      return mapClips(seq, [op.clipId], (c) => withEffects(c, applyEffectOp(effectsOf(c), op)));
    case "removeEffect":
      // Its keyframes go with it, as remove_effect does.
      return mapClips(seq, [op.clipId], (c) => clearKeyframes(withEffects(c, applyEffectOp(effectsOf(c), op)), radiusTarget(op.id)));
    case "value":
      return mapClips(seq, op.clipIds, (c) => editValue(c, op.target, op.value, op.frame, op.axis));
    case "moveKeyframe":
      return mapClips(seq, [op.clipId], (c) => moveKeyframe(c, op.target, op.from, op.to));
    case "clearKeyframes":
      return mapClips(seq, [op.clipId], (c) => clearKeyframes(c, op.target));
    case "keyframe":
      return mapClips(seq, [op.clipId], (c) => {
        if (op.target.property === "effect" && !effectOfTarget(c, op.target)) return c;
        if (op.remove) return removeKeyframe(c, op.target, op.at);
        // A new key goes inside the clip; one already there changes wherever it is (set_keyframe).
        if (!op.set || ((op.at < 0 || op.at >= c.duration) && !keyframeAt(c, op.target, c.start + op.at))) return c;
        return setKeyframe(c, op.target, op.at, op.set.value, op.set.ease);
      });
    case "reset":
      return mapClips(seq, op.clipIds, (c) => resetSection(c, op.section));
    case "frame":
      return { ...seq, frame: { ...seq.frame, ...op.patch } };
    case "settings":
      return applySettings(seq, op.patch);
  }
}

/**
 * Project settings on the demo's sequence. A new frame rate keeps every clip at the same time, to the nearest frame
 * (the engine keeps exact seconds instead).
 * ponytail: keyframe times aren't moved with a rate change in the demo.
 */
function applySettings(seq: Sequence, p: SettingsPatch): Sequence {
  const out: Sequence = { ...seq, frame: { ...seq.frame, ...(p.width ? { width: p.width } : {}), ...(p.height ? { height: p.height } : {}) } };
  if (p.title !== undefined) {
    if (p.title === null) delete out.title;
    else out.title = p.title;
  }
  if (p.target !== undefined) {
    if (p.target === null) delete out.target;
    else out.target = p.target;
  }
  if (p.audioRate) out.audioRate = p.audioRate;
  if (p.rate) {
    const fps = rateValue(p.rate);
    const k = fps / seq.fps;
    const at = (f: Frames) => Math.round(f * k);
    out.fps = fps;
    out.rate = p.rate;
    if (k !== 1) out.clips = seq.clips.map((c) => ({ ...c, start: at(c.start), sourceIn: at(c.sourceIn), duration: Math.max(1, at(c.start + c.duration) - at(c.start)), ...(c.ramps ? { ramps: c.ramps.map((r) => ({ at: r.at * k, duration: r.duration * k, to: r.to, from: r.from * k })) } : {}) }));
  }
  return out;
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

/** A solo an older client stored in the engine that this app isn't applying: shown as stale, a click clears it. */
export const staleSolo = (t: Track): boolean => !!t.storedSolo && !t.soloed;

/** A track is audible unless muted, or another track is soloed and it isn't. */
export function isAudible(seq: Sequence, trackId: Id): boolean {
  const t = seq.tracks.find((x) => x.id === trackId);
  if (!t || t.muted) return false;
  const anySolo = seq.tracks.some((x) => x.soloed);
  return !anySolo || t.soloed;
}

/**
 * Clips under a timeline frame, topmost first. Upper tracks cover lower ones;
 * on the same track the most recently added clip covers earlier ones, matching
 * the "Covers part of …" placement preview.
 */
export function clipsAt(seq: Sequence, frame: Frames): Clip[] {
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  const added = new Map(seq.clips.map((c, i) => [c.id, i]));
  return seq.clips
    .filter((c) => frame >= c.start && frame < clipEnd(c))
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0) || (added.get(b.id) ?? 0) - (added.get(a.id) ?? 0));
}

/** Positional refs, as the engine numbers tracks: pictures V1 at the bottom upward, sound A1 at the top downward. */
function renumberRefs(tracks: Track[]): Track[] {
  const pictures = tracks.filter((t) => t.ref.startsWith("V")).length;
  let v = 0;
  let a = 0;
  return tracks.map((t) => ({ ...t, ref: t.ref.startsWith("V") ? `V${pictures - v++}` : `A${++a}` }));
}

/** A transition op as the engine applies it; one it would refuse changes nothing. */
function applyTransitionOp(seq: Sequence, op: Extract<EditOp, { type: "addTransition" | "updateTransition" | "removeTransition" }>): Sequence {
  const list = transitionsOf(seq);
  const withList = (next: Transition[]): Sequence => {
    const { transitions: _old, ...rest } = seq;
    return next.length ? { ...rest, transitions: next } : rest;
  };
  if (op.type === "removeTransition") return list.some((t) => t.id === op.id) ? withList(list.filter((t) => t.id !== op.id)) : seq;
  const next = op.type === "addTransition" ? op.transition : list.find((t) => t.id === op.id);
  if (!next || (op.type === "addTransition" && list.some((t) => t.id === next.id))) return seq;
  const changed = op.type === "addTransition" ? next : { ...next, ...op.patch };
  if (transitionProblem(seq, changed)) return seq;
  return withList(op.type === "addTransition" ? [...list, changed] : list.map((t) => (t.id === op.id ? changed : t)));
}
