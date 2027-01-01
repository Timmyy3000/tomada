import { cuesOf } from "./captions";
import { isAudible } from "./edits";
import { heldBy } from "./layers";
import { momentsOn } from "./moments";
import { shifted } from "./parts";
import { asFilmed } from "./speed";
import { filmOf, sceneOf } from "./versions";
import type { Clip, Cue, FilmScene, Frames, Id, MediaAsset, Project, SceneName, Sequence, Track } from "./types";

/*
 * Scenes: named timelines inside a film, each placed in it like a clip (the engine calls one a sequence). Not to be mixed
 * up with a 3D scene, which is a layer. A scene knows nothing of the film, and the film only how long it is.
 */

/** Before the id of a scene, where the engine has the hash of a file. */
const SCENE_MEDIA = "sequence:";

/** A scene where it lies in the film: `n` is its place in the order, so it changes when scenes change places. */
export interface PlacedScene {
  n: number;
  scene: FilmScene;
  /** The clip that shows it. */
  clip: Clip;
}

/** The scenes of a film in the order they are seen. */
export function scenesIn(film: Sequence | undefined): PlacedScene[] {
  if (!film?.scenes?.length) return [];
  const known = new Map(film.scenes.map((s) => [s.id, s]));
  const pictures = new Set(film.tracks.filter((t) => t.ref.startsWith("V")).map((t) => t.id));
  return film.clips
    .flatMap((clip) => (clip.scene && pictures.has(clip.trackId) && known.has(clip.scene.id) ? [{ scene: known.get(clip.scene.id)!, clip }] : []))
    .sort((a, b) => a.clip.start - b.clip.start)
    .map((s, i) => ({ n: i + 1, ...s }));
}

/** Stretches of time in one line: those that touch, or nearly, are one, so that a scene with hundreds of layers has few. */
function line(all: readonly { start: Frames; end: Frames }[], near: Frames): [Frames, Frames][] {
  const out: [Frames, Frames][] = [];
  for (const { start, end: to } of [...all].sort((a, b) => a.start - b.start)) {
    const last = out.at(-1);
    if (last && start <= last[1] + near) last[1] = Math.max(last[1], to);
    else out.push([start, to]);
  }
  return out;
}

/** As much of a scene as the film tells of. */
interface Inside {
  fps: number;
  clips: readonly { start: Frames; duration: Frames; sound: boolean }[];
  layers: readonly { start: Frames; end: Frames; text: boolean }[];
}

/** What the film tells of a scene, out of what is in it. */
export function sceneFacts({ fps, clips, layers }: Inside): Pick<FilmScene, "runs" | "layers" | "clips" | "sounds"> & { inside: [Frames, Frames][][] } {
  const placed = clips.map((c) => ({ start: c.start, end: end(c), sound: c.sound }));
  const rows = [layers.filter((l) => l.text), layers.filter((l) => !l.text), placed.filter((c) => !c.sound), placed.filter((c) => c.sound)];
  const sounds = rows[3]!.length;
  // A picture is cut from the next one: pictures that only touch stay apart.
  const near = Math.round(fps / 3);
  const runs = rows.flat().reduce((most, o) => Math.max(most, o.end), 0);
  return { runs, layers: layers.length, clips: placed.length - sounds, sounds, inside: rows.map((r, i) => line(r, i === 2 ? -1 : near)) };
}

/** The film with its scenes, and in each clip of one what stands for a file: how long it is and what it looks like. */
export function withScenes(film: Sequence, scenes: FilmScene[]): Sequence {
  if (!scenes.length) return film;
  const known = new Map(scenes.map((s) => [s.id, s]));
  const audio = new Set(film.tracks.filter((t) => t.ref.startsWith("A")).map((t) => t.id));
  const clips = film.clips.map((c): Clip => {
    const s = c.scene && known.get(c.scene.id);
    if (!s) return c;
    const sound = audio.has(c.trackId);
    // Its place can be longer than there is of it, and is trimmed from there: there is nothing to see in the rest.
    const asset: MediaAsset = { id: c.assetId, name: s.name, kind: sound ? "audio" : "image", duration: Math.max(s.runs, c.sourceIn + c.duration), hasAudio: sound, status: "ready", addedAt: 0, ...(s.picture && !sound ? { url: s.picture, thumbnailUrl: s.picture, width: film.frame.width, height: film.frame.height } : {}) };
    return { ...c, scene: { id: s.id, asset } };
  });
  return { ...film, clips, scenes };
}

/** How much more there is of it than its place shows: below 0 the film shows nothing for so long. */
export const beyond = ({ scene, clip }: Pick<PlacedScene, "scene" | "clip">): Frames => scene.runs - clip.sourceIn - clip.duration;

/** What moves when room is made or closed at a time of the film, and the clips that run across it and stay. */
export interface Room {
  /** The clips, captions and layers themselves: two kinds may use the same id. */
  goes: ReadonlySet<object>;
  moments: ReadonlySet<Id>;
  across: Clip[];
}

const end = (c: { start: Frames; duration: Frames }) => c.start + c.duration;
const outermost = (path: string) => path.split("/")[0]!;

/**
 * The voice each caption belongs to: the clip it lies over longest, on the track the captions were made from, else on one
 * for voices, else any sound under it that isn't music or an effect. Asked for each caption: a film can have a narrator on
 * a track for voices, and an interview on a plain one.
 */
function voices(film: Sequence, but: ReadonlySet<Id>): (cue: Cue) => Clip | undefined {
  const on = (goes: (t: Track) => boolean) => {
    const tracks = new Set(film.tracks.filter((t) => t.ref.startsWith("A") && goes(t)).map((t) => t.id));
    return film.clips.filter((c) => tracks.has(c.trackId) && !but.has(c.id));
  };
  const ranks = [on((t) => t.id === film.captions?.source?.trackId), on((t) => t.role === "voiceover" || t.role === "dialogue"), on((t) => t.role !== "music" && t.role !== "effects")];
  return (cue) => {
    for (const clips of ranks) {
      let best: Clip | undefined;
      let most = 0;
      for (const c of clips) {
        const over = Math.min(cue.end, end(c)) - Math.max(cue.start, c.start);
        // As long over both: the shorter clip is the closer one.
        if (over > most || (over > 0 && over === most && c.duration < best!.duration)) [best, most] = [c, over];
      }
      if (best) return best;
    }
    return undefined;
  };
}

/**
 * What goes along when room is made or closed at `at`. What belongs together goes or stays together: linked clips, a
 * whole group, captions with the voice they lie over, a moment with the clip it follows, and what hangs on a moment with
 * that. Such a whole goes by its earliest part, and what is on its own by its start. `but`: what the room is made for.
 */
export function roomAt(film: Sequence, at: Frames, but: readonly Id[] = []): Room {
  const parent = new Map<string, string>();
  const root = (k: string): string => {
    let top = k;
    while (parent.has(top)) top = parent.get(top)!;
    if (top !== k) parent.set(k, top);
    return top;
  };
  const join = (a: string, b: string) => {
    const [x, y] = [root(a), root(b)];
    if (x !== y) parent.set(x, y);
  };
  const begins: [string, Frames][] = [];
  /** Something with the time it begins at, and its group. The three kinds may use the same id. */
  const know = (key: string, start: Frames, group?: string) => {
    begins.push([key, start]);
    if (group !== undefined) join(key, `group:${outermost(group)}`);
  };
  const clipKey = (id: Id) => `clip:${id}`;
  const momentKey = (id: Id) => `moment:${id}`;

  const own = new Set(but);
  const clips = film.clips.filter((c) => !own.has(c.id));
  for (const c of clips) {
    know(clipKey(c.id), c.start, c.group);
    if (c.linkId !== undefined) join(clipKey(c.id), `link:${c.linkId}`);
  }
  for (const m of film.moments ?? []) {
    know(momentKey(m.id), m.at);
    if (m.clip !== undefined && !own.has(m.clip)) join(momentKey(m.id), clipKey(m.clip));
  }
  for (const l of film.layers ?? []) {
    know(`layer:${l.id}`, l.start, l.group);
    // One that hangs on several goes with the one it starts on.
    const on = l.startsOn?.moment ?? momentsOn(l)[0];
    if (on !== undefined) join(`layer:${l.id}`, momentKey(on));
  }
  // A caption goes with its voice and has no say in when that begins: it may come a breath before it.
  const voiceOf = voices(film, own);
  const cues = cuesOf(film).map((c): [Cue, string] => {
    const voice = c.group === undefined ? voiceOf(c) : undefined;
    if (voice) return [c, clipKey(voice.id)];
    know(`cue:${c.id}`, c.start, c.group);
    return [c, `cue:${c.id}`];
  });

  const first = new Map<string, Frames>();
  for (const [k, start] of begins) first.set(root(k), Math.min(first.get(root(k)) ?? Infinity, start));
  const later = (k: string) => first.get(root(k))! >= at;
  const goes = new Set<object>([...clips.filter((c) => later(clipKey(c.id))), ...(film.layers ?? []).filter((l) => later(`layer:${l.id}`)), ...cues.filter(([, k]) => later(k)).map(([c]) => c)]);
  return { goes, moments: new Set((film.moments ?? []).filter((m) => later(momentKey(m.id))).map((m) => m.id)), across: clips.filter((c) => !goes.has(c) && c.start < at && end(c) > at) };
}

/** The film with that room made: `by` below 0 closes it. */
export function withRoom(film: Sequence, room: Room, by: Frames): Sequence {
  if (!by) return film;
  const was = new Map((film.layers ?? []).map((l) => [l.id, l]));
  const now = shifted(film, (o) => room.goes.has(o), by);
  return {
    ...now,
    // They still hang on their moments, which go as far.
    ...(now.layers ? { layers: now.layers.map((l) => { const { startsOn, endsOn } = was.get(l.id)!; return room.goes.has(was.get(l.id)!) && (startsOn || endsOn) ? { ...l, ...(startsOn ? { startsOn } : {}), ...(endsOn ? { endsOn } : {}) } : l; }) } : {}),
    ...(now.moments ? { moments: now.moments.map((m) => (room.moments.has(m.id) ? { ...m, at: m.at + by } : m)).sort((a, b) => a.at - b.at) } : {}),
  };
}

const quoted = (words: string) => {
  const line = words.replace(/\s+/g, " ").trim();
  return `“${line.length > 40 ? `${line.slice(0, 39).trimEnd()}…` : line}”`;
};

/** Why what goes along can't, in words for a person: something is locked, or it would land on something that stays. */
export function roomProblem(film: Sequence, room: Room, after: Sequence, named: (clip: Clip) => string | undefined): string | null {
  const goes = (o: object) => room.goes.has(o);
  const shut = film.tracks.find((t) => t.locked && film.clips.some((c) => c.trackId === t.id && goes(c)));
  if (shut) return `${shut.ref} is locked, so its later clips can’t move along. Unlock it first.`;
  if (film.captions?.locked && cuesOf(film).some(goes)) return "The captions are locked, so later ones can’t move along. Unlock them first.";
  const layer = film.layers?.find((l) => goes(l) && (l.locked || heldBy(film.layerGroups, l.group, "locked")));
  if (layer) return `${layer.kind === "text" && layer.words ? quoted(layer.words) : "A graphic"} is locked, so it can’t move along. Unlock it first.`;
  // A dissolve needs both its clips side by side.
  const torn = film.transitions?.find((t) => {
    const [from, to] = [t.from, t.to].map((id) => film.clips.find((c) => c.id === id));
    return from && to && goes(from) !== goes(to);
  });
  if (torn) return "A dissolve would come apart: one of its clips moves along and the other stays. Remove the dissolve first.";
  for (const t of after.tracks) {
    const row = after.clips.filter((c) => c.trackId === t.id).sort((a, b) => a.start - b.start);
    const i = row.findIndex((c, k) => k > 0 && c.start < end(row[k - 1]!));
    if (i < 1) continue;
    const [late, stays] = [named(row[i]!), named(row[i - 1]!)];
    return `${late && stays ? `${late} would land on ${stays}` : "A later clip would land on one that stays"}. Move or shorten one of them first.`;
  }
  const cues = cuesOf(after);
  const i = cues.findIndex((c, k) => k > 0 && c.start < cues[k - 1]!.end);
  return i > 0 ? `The caption ${quoted(cues[i]!.text)} would land on the one before it. Move or shorten one of them first.` : null;
}

export type SceneOp =
  /** Its place becomes as long as there is of it, and what comes after moves along. */
  | { type: "fitScene"; clipId: Id }
  /** An empty one, at `at`, with room made for it. */
  | { type: "addScene"; id: Id; clipId: Id; name: string; at: Frames; duration: Frames }
  | { type: "nameScene"; id: Id; name: string }
  /** The sound of a scene beside its picture, on the row for sound with this place among them, linked to it. */
  | { type: "sceneSound"; clipId: Id; track: number };

/** How long an empty scene is in the film. */
export const EMPTY_SECONDS = 5;

/** What one of these does to the film, and what has to be said of it. Throws, for a person, why it can't be. */
export function planScene(film: Sequence, op: SceneOp, name: (clip: Clip) => string | undefined = () => undefined): { film: Sequence; by: Frames; across: Clip[]; problem: string | null } {
  const named = (c: Clip) => {
    const at = scenesIn(film).find((s) => s.scene.id === c.scene?.id);
    return at ? `Scene ${at.n}` : name(c);
  };
  if (op.type === "nameScene") return { film: { ...film, scenes: film.scenes?.map((s) => (s.id === op.id ? { ...s, name: op.name } : s)) ?? [] }, by: 0, across: [], problem: null };
  if (op.type === "addScene") {
    const room = roomAt(film, op.at);
    const track = film.tracks.filter((t) => t.ref.startsWith("V")).at(-1)!;
    const scene: FilmScene = { id: op.id, name: op.name, runs: 0, layers: 0, clips: 0, sounds: 0 };
    const clip: Clip = { id: op.clipId, trackId: track.id, assetId: sceneAsset(op.id), scene: { id: op.id }, start: op.at, sourceIn: 0, duration: op.duration };
    const made = withRoom(film, room, op.duration);
    const after = { ...made, clips: [...made.clips, clip], scenes: [...(made.scenes ?? []), scene] };
    return { film: after, by: op.duration, across: room.across, problem: roomProblem(film, room, after, named) };
  }
  if (op.type === "sceneSound") {
    const c = film.clips.find((x) => x.id === op.clipId);
    if (!c) throw new Error("That scene isn’t in the film any more.");
    const ref = `A${op.track + 1}`;
    const there = film.tracks.filter((t) => t.ref.startsWith("A"))[op.track];
    const track: Track = there ?? { id: `t-${ref.toLowerCase()}`, ref, role: "audio", initialRole: "audio", hidden: false, muted: false, locked: false, soloed: false, color: null };
    const link = c.linkId ?? `link-${c.id}`;
    const { linkId: _was, ...rest } = c;
    return { film: { ...film, tracks: there ? film.tracks : [...film.tracks, track], clips: [...film.clips.map((x) => (x.id === c.id ? { ...x, linkId: link } : x)), { ...rest, id: `${c.id}-sound`, trackId: track.id, linkId: link }] }, by: 0, across: [], problem: null };
  }
  const { by, pair, end: at } = fitOf(film, op.clipId);
  const room = roomAt(film, at, pair);
  const moved = withRoom(film, room, by);
  const after = { ...moved, clips: moved.clips.map((c) => (pair.includes(c.id) ? { ...c, duration: c.duration + by } : c)) };
  return { film: after, by, across: room.across, problem: roomProblem(film, room, after, named) };
}

/** What fitting a scene's place comes to: how much longer it gets, with which clips, where it ends now, and whether anything comes after. Throws, for a person, why it can't be. */
export function fitOf(film: Sequence, clipId: Id): { by: Frames; pair: Id[]; end: Frames; moves: boolean } {
  const placed = scenesIn(film).find((s) => s.clip.id === clipId);
  if (!placed) throw new Error("That scene isn’t in the film any more.");
  const by = beyond(placed);
  const { clip } = placed;
  if (clip.duration + by <= 0) throw new Error("There is nothing in this part of the scene. Remove it, or show another part of it.");
  const pair = [clip, ...film.clips.filter((c) => c.id !== clip.id && clip.linkId !== undefined && c.linkId === clip.linkId && end(c) === end(clip))].map((c) => c.id);
  const room = roomAt(film, end(clip), pair);
  return { by, pair, end: end(clip), moves: room.goes.size + room.moments.size > 0 };
}

/** The first row for sound that is free where a scene lies, by its place among them; a new one below them all when none is. */
export function soundRowFor(film: Sequence, clip: Clip): number {
  const rows = film.tracks.filter((t) => t.ref.startsWith("A"));
  const free = rows.findIndex((t) => !t.locked && t.role !== "music" && !film.clips.some((c) => c.trackId === t.id && c.start < end(clip) && end(c) > clip.start));
  return free < 0 ? rows.length : free;
}

/** Whether a scene has sound that the film doesn't play: it was placed before there was any. */
export const unheard = (film: Sequence, { scene, clip }: Pick<PlacedScene, "scene" | "clip">): boolean => scene.sounds > 0 && !film.clips.some((c) => c.scene?.id === scene.id && film.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("A") && c.start < end(clip) && end(c) > clip.start);

/** Where a new scene goes: behind the one at `frame` (`after` is its number), else to the next cut from there on. */
export function newSceneAt(film: Sequence, frame: Frames): { at: Frames; after?: number } {
  const under = scenesIn(film).find(({ clip: c }) => c.start <= frame && frame < end(c));
  if (under) return { at: end(under.clip), after: under.n };
  const pictures = new Set(film.tracks.filter((t) => t.ref.startsWith("V")).map((t) => t.id));
  const cuts = film.clips.filter((c) => pictures.has(c.trackId)).flatMap((c) => [c.start, end(c)]);
  const next = Math.min(...cuts.filter((at) => at >= frame));
  return { at: Number.isFinite(next) ? next : Math.max(0, ...film.clips.map(end), film.graphicsEnd ?? 0) };
}

/** Where the film shows the open scene: the clip it was entered by, and which frames of the scene are in it. Null in the film, and where the clip goes at another speed. */
export function filmHere(project: Pick<Project, "id" | "film">, entered: Id | null): FilmPlace | null {
  const id = sceneOf(project.id);
  if (!project.film || id === null) return null;
  const all = scenesIn(project.film).filter((s) => s.scene.id === id);
  const clip = (all.find((s) => s.clip.id === entered) ?? all[0])?.clip;
  return clip && asFilmed(clip) ? placeOf(clip) : null;
}
export interface FilmPlace {
  /** The frames of the scene that the film shows, `to` not included. */
  from: Frames;
  to: Frames;
  /** From a frame of the scene to that of the film. */
  by: Frames;
}
// One for each clip: what is asked of a store has to be the same thing while nothing changed.
const places = new WeakMap<Clip, FilmPlace>();
function placeOf(clip: Clip): FilmPlace {
  let at = places.get(clip);
  if (!at) places.set(clip, (at = { from: clip.sourceIn, to: clip.sourceIn + clip.duration, by: clip.start - clip.sourceIn }));
  return at;
}

/** What is said in the film while it shows the scene, on the scene's clock: its own clips on tracks for a voice, cut to that place. */
export function filmVoice(film: Sequence, { from, to, by }: FilmPlace): Clip[] {
  const voices = new Set(film.tracks.filter((t) => t.ref.startsWith("A") && t.role !== "music" && t.role !== "effects" && isAudible(film, t.id)).map((t) => t.id));
  return film.clips.flatMap((c) => {
    const [start, stop] = [Math.max(from, c.start - by), Math.min(to, end(c) - by)];
    return voices.has(c.trackId) && !c.scene && stop > start ? [{ ...c, start, duration: stop - start, sourceIn: c.sourceIn + start - (c.start - by) }] : [];
  });
}

/** The whole film, also while one of its scenes is open. */
export const wholeFilm = (project: Pick<Project, "sequence" | "film">): Sequence => project.film ?? project.sequence;
/** The project as it is with the film open: what an export or a copy is of, whatever is being worked on. */
export function filmProject(project: Project): Project {
  const { film, ...rest } = project;
  return film ? { ...rest, id: filmOf(project.id), sequence: film } : project;
}

/** Why nothing in a scene can change, in words for a person: every clip that shows it is locked in the film. */
export function sceneLock(film: Sequence, id: Id): string | null {
  const shows = scenesIn(film).filter((s) => s.scene.id === id);
  const locks = shows.map(({ clip }) => {
    const track = film.tracks.find((t) => t.id === clip.trackId && t.locked);
    if (track) return `${track.ref} is locked`;
    return heldBy(film.layerGroups, clip.group, "locked") ? `the group “${outermost(clip.group!)}” is locked` : null;
  });
  const first = locks[0];
  return first && locks.every((l) => l !== null) ? `Scene ${shows[0]!.n} can’t change: ${first} in the film. Unlock it there first.` : null;
}

/** What an agent is told of a scene: the one that is open, or with `clipId` the one that clip shows. */
export function sceneName(project: Project, clipId?: Id): SceneName | undefined {
  const id = clipId === undefined ? sceneOf(project.id) : project.sequence.clips.find((c) => c.id === clipId)?.scene?.id;
  const scene = wholeFilm(project).scenes?.find((s) => s.id === id);
  return scene && { id: scene.id, name: scene.name };
}

/** What stands in a clip of a scene for the file it doesn't have. */
export const sceneAsset = (id: Id): Id => `${SCENE_MEDIA}${id}`;
/** Its id, from there; undefined for a file. */
export const sceneIn = (asset: Id): Id | undefined => (asset.startsWith(SCENE_MEDIA) ? asset.slice(SCENE_MEDIA.length) : undefined);

/** "Scene 5 is 77.0 s long in the film now. 2 clips run across its end and stayed." */
export function roomSays(what: string, across: readonly Clip[], it = "it"): string {
  if (!across.length) return what;
  return `${what} ${across.length === 1 ? `1 clip runs across ${it} and stayed` : `${across.length} clips run across ${it} and stayed`}.`;
}
