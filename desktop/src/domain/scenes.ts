import { cuesOf } from "./captions";
import { heldBy } from "./layers";
import { momentsOn } from "./moments";
import { shifted } from "./parts";
import { filmOf, sceneOf } from "./versions";
import type { Clip, Cue, FilmScene, Frames, Id, Project, SceneName, Sequence, Track } from "./types";

/*
 * Scenes: named timelines inside a film, each placed in it like a clip (the engine calls one a sequence). Not to be mixed
 * up with a 3D scene, which is a layer. A scene knows nothing of the film, and the film only how long it is.
 */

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

/** What the film tells of a scene, out of what is in it. */
export function sceneFacts(seq: Sequence): Pick<FilmScene, "runs" | "layers" | "clips" | "sounds"> & { inside: [Frames, Frames][][] } {
  const heard = new Set(seq.tracks.filter((t) => t.ref.startsWith("A")).map((t) => t.id));
  const placed = seq.clips.map((c) => ({ start: c.start, end: end(c), sound: heard.has(c.trackId) }));
  const layers = seq.layers ?? [];
  const rows = [layers.filter((l) => l.kind === "text"), layers.filter((l) => l.kind !== "text"), placed.filter((c) => !c.sound), placed.filter((c) => c.sound)];
  const sounds = rows[3]!.length;
  // A picture is cut from the next one: pictures that only touch stay apart.
  const near = Math.round(seq.fps / 3);
  return { runs: Math.max(0, seq.graphicsEnd ?? 0, ...rows.flat().map((o) => o.end)), layers: layers.length, clips: placed.length - sounds, sounds, inside: rows.map((r, i) => line(r, i === 2 ? -1 : near)) };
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
  | { type: "nameScene"; id: Id; name: string };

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
  const placed = scenesIn(film).find((s) => s.clip.id === op.clipId);
  if (!placed) throw new Error("That scene isn’t in the film any more.");
  const by = beyond(placed);
  const { clip } = placed;
  if (clip.duration + by <= 0) throw new Error("There is nothing in this part of the scene. Remove it, or show another part of it.");
  const pair = film.clips.filter((c) => c.id === clip.id || (clip.linkId !== undefined && c.linkId === clip.linkId && end(c) === end(clip))).map((c) => c.id);
  const room = roomAt(film, end(clip), pair);
  const moved = withRoom(film, room, by);
  const after = { ...moved, clips: moved.clips.map((c) => (pair.includes(c.id) ? { ...c, duration: c.duration + by } : c)) };
  return { film: after, by, across: room.across, problem: roomProblem(film, room, after, named) };
}

/** Where a new scene goes: behind the one at `frame` (`after` is its number), else to the next cut from there on. */
export function newSceneAt(film: Sequence, frame: Frames): { at: Frames; after?: number } {
  const under = scenesIn(film).find(({ clip: c }) => c.start <= frame && frame < end(c));
  if (under) return { at: end(under.clip), after: under.n };
  const pictures = new Set(film.tracks.filter((t) => t.ref.startsWith("V")).map((t) => t.id));
  const cuts = film.clips.filter((c) => pictures.has(c.trackId)).flatMap((c) => [c.start, end(c)]);
  const next = Math.min(...cuts.filter((at) => at >= frame));
  return { at: Number.isFinite(next) ? next : Math.max(0, ...film.clips.map(end), film.graphicsEnd ?? 0) };
}

/** The whole film, also while one of its scenes is open. */
export const wholeFilm = (project: Pick<Project, "sequence" | "film">): Sequence => project.film ?? project.sequence;
/** The project as it is with the film open: what an export or a copy is of, whatever is being worked on. */
export function filmProject(project: Project): Project {
  const { film, ...rest } = project;
  return film ? { ...rest, id: filmOf(project.id), sequence: film } : project;
}

/** What an agent is told of a scene: the one that is open, or with `clipId` the one that clip shows. */
export function sceneName(project: Project, clipId?: Id): SceneName | undefined {
  const id = clipId === undefined ? sceneOf(project.id) : project.sequence.clips.find((c) => c.id === clipId)?.scene?.id;
  const scene = wholeFilm(project).scenes?.find((s) => s.id === id);
  return scene && { id: scene.id, name: scene.name };
}

/** What stands in a clip of a scene for the file it doesn't have. */
export const sceneAsset = (id: Id): Id => `scene:${id}`;

/** "Scene 5 is 77.0 s long in the film now. 2 clips run across its end and stayed." */
export function roomSays(what: string, across: readonly Clip[]): string {
  if (!across.length) return what;
  return `${what} ${across.length === 1 ? "1 clip runs across it and stayed" : `${across.length} clips run across it and stayed`}.`;
}
