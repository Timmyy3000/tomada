import { applyEdit, clipEnd, rateValue } from "./edits";
import { cuesOf } from "./captions";
import { within } from "./layers";
import { nameProblem } from "./parts";
import { planScene, sceneAsset } from "./scenes";
import type { Clip, Cue, FilmScene, Frames, Id, Sequence, Track } from "./types";
import type { Layer } from "./layers";

/*
 * Scenes made of what is in a film already, taken apart again, or brought in from another project. The engine does it; the
 * demo does the same with these, and the app asks them beforehand whether something is in the way.
 */

export type SceneMaking =
  /** What is chosen becomes a scene in its own place. `clipIds` with all they are linked with, or a whole `group`. */
  | { type: "makeScene"; id: Id; clipId: Id; name: string; clipIds: Id[]; group?: string }
  /** What is in it goes back to the film, as a group with its name. */
  | { type: "apartScene"; clipId: Id }
  /** The films of other projects, one after the other from `at` on, with room made for them all. */
  | { type: "importScenes"; at: Frames; scenes: SceneImport[]; /** An empty film takes their size and rates first, in the same step. */ format?: FilmFormat };

/** What a scene has in common with its film. `rate` is exact: "30", "30000/1001". */
export interface FilmFormat {
  width: number;
  height: number;
  rate: string;
  audioRate: number;
}
/** What of `mine` isn't as `other` has it, in words that name whose that is ("this film", "Part 1"); null when all is. */
export function formatProblem(mine: FilmFormat, other: FilmFormat, whose: string): string | null {
  const rate = (r: string) => String(Math.round(rateValue(r) * 1000) / 1000);
  if (mine.width !== other.width || mine.height !== other.height) return `It is ${mine.width} × ${mine.height}, ${whose} is ${other.width} × ${other.height}.`;
  if (rate(mine.rate) !== rate(other.rate)) return `It has ${rate(mine.rate)} frames a second, ${whose} has ${rate(other.rate)}.`;
  return mine.audioRate === other.audioRate ? null : `Its sound has ${mine.audioRate} Hz, ${whose} has ${other.audioRate}.`;
}
export const formatOf = (film: Sequence): FilmFormat => ({ width: film.frame.width, height: film.frame.height, rate: film.rate ?? String(film.fps), audioRate: film.audioRate ?? 48000 });
/** Nothing is in it yet, so nothing would look different in another size. */
export const isEmpty = (film: Sequence): boolean => !film.clips.length && !film.layers?.length && !cuesOf(film).length;

/** Another project's film on its way in. `file` is the path of the project. */
export interface SceneImport {
  id: Id;
  clipId: Id;
  name: string;
  file: string;
  duration: Frames;
  sound: boolean;
  /** The level of its whole mix, which goes to the clip with its sound. */
  gainDb?: number;
}
type ImportScenes = Extract<SceneMaking, { type: "importScenes" }>;

/** Each with where it begins. */
export function placesOf({ at, scenes }: ImportScenes): (SceneImport & { start: Frames })[] {
  let start = at;
  return scenes.map((s) => ({ ...s, start: (start += s.duration) - s.duration }));
}

/** By name as people count, 2 before 10; two of the same name by where they lie. */
export const byName = (a: { name: string; file: string }, b: { name: string; file: string }): number => a.name.localeCompare(b.name, undefined, { numeric: true }) || a.file.localeCompare(b.file, undefined, { numeric: true });

const root = (path: string) => path.split("/")[0]!;
const isPicture = (film: Sequence, c: Clip) => !!film.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V");
const rank = (film: Sequence, c: Clip) => film.tracks.findIndex((t) => t.id === c.trackId);

export interface Chosen {
  clips: Clip[];
  layers: Layer[];
  cues: Cue[];
  start: Frames;
  end: Frames;
}

/** What goes into a scene with these clips, or with this group: what is linked with them, and their groups whole. */
export function chosenFor(film: Sequence, clipIds: readonly Id[], group?: string): Chosen {
  const ids = new Set(clipIds);
  const groups = new Set(group === undefined ? [] : [group]);
  // One more round for each thing that joined: a link can lead to a group, and that to another link.
  for (let size = -1; size !== ids.size + groups.size; ) {
    size = ids.size + groups.size;
    const links = new Set(film.clips.filter((c) => ids.has(c.id)).flatMap((c) => c.linkId ?? []));
    for (const c of film.clips) if (ids.has(c.id) || (c.linkId !== undefined && links.has(c.linkId)) || (c.group !== undefined && groups.has(root(c.group)))) {
      ids.add(c.id);
      if (c.group !== undefined) groups.add(root(c.group));
    }
  }
  const inGroup = (o: { group?: string }) => [...groups].some((g) => within(o.group, g));
  const clips = film.clips.filter((c) => ids.has(c.id));
  const layers = (film.layers ?? []).filter(inGroup);
  const cues = cuesOf(film).filter(inGroup);
  const spans = [...clips.map((c) => [c.start, clipEnd(c)] as const), ...[...layers, ...cues].map((o) => [o.start, o.end] as const)];
  return { clips, layers, cues, start: Math.min(...spans.map(([a]) => a)), end: Math.max(...spans.map(([, b]) => b)) };
}

/** Why these can't become a scene, in words for a person; null when they can. */
export function makeProblem(film: Sequence, { clips, layers }: Chosen, name: (c: Clip) => string): string | null {
  if (!clips.length && !layers.length) return "Select what is to become a scene first.";
  const inside = clips.find((c) => c.scene);
  if (inside) return "A scene can’t hold another scene yet. Leave the scenes out of the selection.";
  const pictures = clips.filter((c) => isPicture(film, c));
  if (!pictures.length && !layers.length) return "A scene needs something to see. Select a video or a picture as well.";
  const locked = clips.map((c) => film.tracks.find((t) => t.id === c.trackId)).find((t) => t?.locked);
  if (locked) return `${locked.ref} is locked. Unlock it first.`;
  // The film would look different: what stays between two of them would come to lie over both or under both.
  // Only what the engine is sure to refuse as well: it knows more, such as what lies where at each moment.
  const chosen = new Set(clips);
  const between = film.clips.find((c) => {
    if (chosen.has(c) || !isPicture(film, c)) return false;
    const met = pictures.filter((p) => p.start < clipEnd(c) && clipEnd(p) > c.start).map((p) => rank(film, p) - rank(film, c));
    return met.some((by) => by < 0) && met.some((by) => by > 0);
  });
  return between ? `${name(between)} lies among them and isn’t selected. Select it too, or move it away.` : null;
}

const track = (ref: string): Track => ({ id: `t-${ref}`, ref, role: ref.startsWith("V") ? "video" : "audio", initialRole: ref.startsWith("V") ? "video" : "audio", hidden: false, muted: false, locked: false, soloed: false, color: null });

/** The rows with something on them, numbered anew from the lowest picture and the topmost sound. */
function ownRows(film: Sequence, clips: readonly Clip[]): { tracks: Track[]; to: Map<Id, Id> } {
  const used = film.tracks.filter((t) => clips.some((c) => c.trackId === t.id));
  const pictures = used.filter((t) => t.ref.startsWith("V"));
  const sounds = used.filter((t) => t.ref.startsWith("A"));
  const named = (t: Track, ref: string): Track => ({ ...t, id: `t-${ref}`, ref });
  const tracks = [...(pictures.length ? pictures.map((t, i) => named(t, `V${pictures.length - i}`)) : [track("V1")]), ...(sounds.length ? sounds.map((t, i) => named(t, `A${i + 1}`)) : [track("A1")])];
  const all = [...pictures, ...sounds];
  const mine = tracks.filter((t) => (t.ref.startsWith("V") ? pictures.length : sounds.length));
  return { tracks, to: new Map(all.map((t, i) => [t.id, mine[i]!.id])) };
}

const shiftedBy = <T extends { start: Frames; end: Frames }>(all: readonly T[], by: Frames): T[] => all.map((o) => ({ ...o, start: o.start + by, end: o.end + by }));

/** The film with the scene in the place of what it is made of, and what is in the scene. */
export function makeScene(film: Sequence, op: Extract<SceneMaking, { type: "makeScene" }>): { film: Sequence; inside: Sequence } {
  const chosen = chosenFor(film, op.clipIds, op.group);
  const { clips, layers, cues, start, end } = chosen;
  const { tracks, to } = ownRows(film, clips);
  const ids = new Set(clips.map((c) => c.id));
  const [mine, said] = [new Set(layers), new Set(cues)];
  const groups = new Set([...clips, ...layers, ...cues].flatMap((o) => (o.group === undefined ? [] : [root(o.group)])));
  const of = (path: string) => groups.has(root(path));
  const inside: Sequence = {
    fps: film.fps,
    ...(film.rate ? { rate: film.rate } : {}),
    frame: film.frame,
    tracks,
    clips: clips.map((c) => ({ ...c, trackId: to.get(c.trackId)!, start: c.start - start })),
    ...(layers.length ? { layers: shiftedBy(layers, -start) } : {}),
    ...(cues.length && film.captions ? { captions: { ...film.captions, id: `${op.id}-cc`, cues: shiftedBy(cues, -start) } } : {}),
    ...(film.layerGroups?.some((g) => of(g.path)) ? { layerGroups: film.layerGroups.filter((g) => of(g.path)) } : {}),
  };
  const pictures = clips.filter((c) => isPicture(film, c)).sort((a, b) => rank(film, b) - rank(film, a));
  const sound = clips.filter((c) => !isPicture(film, c)).sort((a, b) => rank(film, a) - rank(film, b))[0];
  const place = { assetId: sceneAsset(op.id), scene: { id: op.id }, start, sourceIn: 0, duration: end - start };
  const shows: Clip = { id: op.clipId, trackId: pictures[0]?.trackId ?? film.tracks.filter((t) => t.ref.startsWith("V")).at(-1)!.id, ...place, ...(sound ? { linkId: `link-${op.clipId}` } : {}) };
  const scene: FilmScene = { id: op.id, name: op.name, runs: end - start, layers: layers.length, clips: pictures.length, sounds: clips.length - pictures.length };
  return {
    inside,
    film: {
      ...film,
      clips: [...film.clips.filter((c) => !ids.has(c.id)), shows, ...(sound ? [{ id: `${op.clipId}-sound`, trackId: sound.trackId, ...place, linkId: `link-${op.clipId}` }] : [])],
      ...(film.layers ? { layers: film.layers.filter((l) => !mine.has(l)) } : {}),
      ...(film.captions ? { captions: { ...film.captions, cues: film.captions.cues.filter((c) => !said.has(c)) } } : {}),
      ...(film.layerGroups ? { layerGroups: film.layerGroups.filter((g) => !of(g.path)) } : {}),
      scenes: [...(film.scenes ?? []), scene],
    },
  };
}

/** Why a scene can't be taken apart; null when it can. */
export function apartProblem(film: Sequence, clip: Clip): string | null {
  const id = clip.scene?.id;
  if (film.clips.some((c) => c.id !== clip.id && c.scene?.id === id && isPicture(film, c))) return "The film shows this scene in several places. Delete the others first.";
  const locked = film.tracks.find((t) => t.locked && film.clips.some((c) => c.trackId === t.id && c.scene?.id === id));
  return locked ? `${locked.ref} is locked. Unlock it first.` : null;
}

/** The name of a scene for the group it becomes, with a number where that is taken. */
export function groupNameFor(film: Sequence, name: string): string {
  const plain = name.replace(/\//g, "-").trim() || "Scene";
  for (let n = 1; ; n++) {
    const to = n === 1 ? plain : `${plain} ${n}`;
    if (!nameProblem(film, to)) return to;
  }
}

/** The film with what is in the scene in its place, as a group called `group`. What its place cut off stays off. */
export function takeSceneApart(film: Sequence, clip: Clip, inside: Sequence, group: string): Sequence {
  const by = clip.start - clip.sourceIn;
  const [from, to] = [clip.start, clipEnd(clip)];
  const under = (path: string | undefined) => (path === undefined ? group : `${group}/${path}`);
  const taken = new Set([...film.clips, ...(film.layers ?? []), ...cuesOf(film)].map((o) => o.id));
  const fresh = (id: Id) => (taken.has(id) ? `${group}-${id}`.replace(/[^\w-]+/g, "-") : id);
  const span = <T extends { start: Frames; end: Frames; id: Id; group?: string }>(o: T): T[] => {
    const [start, end] = [Math.max(from, o.start + by), Math.min(to, o.end + by)];
    return end > start ? [{ ...o, id: fresh(o.id), start, end, group: under(o.group) }] : [];
  };
  const gone = new Set(film.clips.filter((c) => c.scene?.id === clip.scene?.id).map((c) => c.id));
  const heard = film.clips.find((c) => gone.has(c.id) && c.id !== clip.id);
  const left = film.clips.filter((c) => !gone.has(c.id));
  const tracks = [...film.tracks];
  /** The lowest picture goes where the scene was, the topmost sound where its sound was; each other one to a row of its own. */
  const rowFor = (t: Track): Id => {
    const first = t.ref === "V1" ? clip.trackId : t.ref === "A1" ? heard?.trackId : undefined;
    if (first) return first;
    const kind = t.ref[0]!;
    const row = { ...t, ...track(`${kind}${tracks.filter((x) => x.ref.startsWith(kind)).length + 1}`) };
    if (kind === "V") tracks.unshift(row);
    else tracks.push(row);
    return row.id;
  };
  const rows = new Map([...inside.tracks].reverse().filter((t) => inside.clips.some((c) => c.trackId === t.id)).map((t) => [t.id, rowFor(t)]));
  const clips = inside.clips.flatMap((c): Clip[] => {
    const [start, end] = [Math.max(from, c.start + by), Math.min(to, clipEnd(c) + by)];
    return end > start ? [{ ...c, id: fresh(c.id), trackId: rows.get(c.trackId)!, start, duration: end - start, sourceIn: c.still ? 0 : c.sourceIn + start - c.start - by, group: under(c.group), ...(c.linkId ? { linkId: `${group}-${c.linkId}` } : {}) }] : [];
  });
  const layers = (inside.layers ?? []).flatMap(span);
  const cues = cuesOf(inside).flatMap(span);
  const scenes = film.scenes?.filter((s) => s.id !== clip.scene?.id) ?? [];
  const { scenes: _was, ...rest } = film;
  return {
    ...rest,
    tracks,
    clips: [...left, ...clips],
    ...(film.layers || layers.length ? { layers: [...(film.layers ?? []), ...layers] } : {}),
    ...(cues.length ? { captions: { ...(film.captions ?? inside.captions!), cues: [...cuesOf(film), ...cues].sort((a, b) => a.start - b.start) } } : {}),
    ...(inside.layerGroups?.length ? { layerGroups: [...(film.layerGroups ?? []), ...inside.layerGroups.map((g) => ({ ...g, path: under(g.path) }))] } : {}),
    ...(scenes.length ? { scenes } : {}),
  };
}

/** The film with room for other projects' films, and their clips there. What is in them is the scenes'. */
export function placeImports(was: Sequence, op: ImportScenes, name: (clip: Clip) => string | undefined = () => undefined) {
  const film = op.format ? applyEdit(was, { type: "settings", patch: op.format }, () => Number.MAX_SAFE_INTEGER) : was;
  // Room for all of them is made once, as for one that is as long as they are together.
  const all = "all of them";
  const plan = planScene(film, { type: "addScene", id: all, clipId: all, name: "", at: op.at, duration: op.scenes.reduce((sum, s) => sum + s.duration, 0) }, name);
  const places = placesOf(op);
  return {
    ...plan,
    film: {
      ...plan.film,
      clips: plan.film.clips.flatMap((c) => (c.id === all ? places.map((s): Clip => ({ ...c, id: s.clipId, assetId: sceneAsset(s.id), scene: { id: s.id }, start: s.start, duration: s.duration })) : [c])),
      scenes: plan.film.scenes!.flatMap((s) => (s.id === all ? places.map(({ id, name }) => ({ ...s, id, name })) : [s])),
    },
  };
}
