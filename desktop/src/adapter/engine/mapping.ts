import { chosenFor, placesOf } from "../../domain/sceneEdits";
import { fitOf, roomAt, sceneAsset, sceneFacts, sceneIn } from "../../domain/scenes";
import type { EditOp } from "../../domain/edits";
import { UNKNOWN_LENGTH } from "../../domain/clips";
import type { Made, CaptionStyle, CaptionTrack, Clip, Cue, FrameSettings, Id, KeyTarget, KeyTrack, KeyValue, MediaAsset, Sequence, Track, TrackRole, Transform } from "../../domain/types";
import type { ClipLevels } from "../../domain/mix";
import { captionWords, DEFAULT_CAPTION_STYLE, guessedStarts } from "../../domain/captions";
import { VARIES } from "../../domain/speed";
import { effectProblem } from "../../domain/effects";
import { flagged, groupName, within, withGroups, type Layer, type LayerGroup, type ScenePart } from "../../domain/layers";
import { momentsOn, type Hangs, type Moment } from "../../domain/moments";
import { animationOf, laneKey, lanesOf, movesOf, type RawFigure, type RawLane, type RawMotion } from "./layerMotion";
import { changesIn, groupChange } from "../../domain/layerEdits";
import { layerOps, SEPARATORS, type RawLayer } from "./layerOps";
import { layersOnly, layerTargets } from "../../domain/parts";
import { basePosition, baseValue, DEFAULT_TRANSFORM, easeOfNew, editValue, effectOfTarget, keyframesOf, transformOf, typedKey } from "../../domain/properties";
import { around, atRest, type Count, type Separator } from "../../domain/count";
import { EngineError } from "./mcp";
import { mediaPath, outsideWorkspace, stripVerbatim } from "./paths";
import { filmEnd } from "./filmEnd";
import { add, eq, formatTime, frameAt, framesIn, framesToTime, frameTime, mul, parseTime, rational, spanFrames, sub, toNumber, type Rational } from "./time";
import type { AudioRole, EngineCaptions, EngineCaptionStyle, EngineCaptionStylePatch, EngineClip, EngineCue, EngineKeyValue, EngineLaneRef, EngineGraph, EngineLayerGroup, EngineMoment, EngineTie, EngineMedia, EngineNumber, EngineOp, EngineSequence, EngineTimeline, Time } from "./wire";

/*
 * Engine state <-> UI types. Pure functions; the engine stays the authority.
 *
 * Tracks: engine video track k is UI "V{k+1}", audio track k is "A{k+1}"; the
 * track id and its ref are the same string. Video tracks run V1..Vn where n is
 * the highest used (at least 1), audio A1..An likewise. Display order is
 * Vn..V1 then A1..An, so the top picture is on top, as the engine paints it.
 */

/** The engine's backdrop is an image, not a colour; with none it shows black. */
const BACKDROP = "#000000";

export interface TrackRef {
  stream: "video" | "audio";
  /** Engine track number. */
  track: number;
}

export function trackId(stream: "video" | "audio", track: number): Id {
  return `${stream === "video" ? "V" : "A"}${track + 1}`;
}

export function parseTrackId(id: Id): TrackRef | null {
  const m = /^([VA])([1-9]\d*)$/.exec(id);
  if (!m) return null;
  const track = Number(m[2]) - 1;
  if (track > 63) return null;
  return { stream: m[1] === "V" ? "video" : "audio", track };
}

const AUDIO_ROLES: readonly AudioRole[] = ["dialogue", "voiceover", "music", "effects", "audio"];

function track(id: Id, role: TrackRole, initialRole: TrackRole, muted: boolean, storedSolo: boolean): Track {
  return { id, ref: id, role, initialRole, hidden: false, muted, locked: false, soloed: false, color: null, ...(storedSolo ? { storedSolo: true as const } : {}) };
}

/** Suffix of the sound clip linked to picture clip X: its id is `X-sound`. */
export const SOUND_SUFFIX = "-sound";
export const soundIdFor = (videoId: string) => `${videoId}${SOUND_SUFFIX}`;

/**
 * Linked picture and sound. The engine keeps links since 0.50.0: clips with the same `link` belong together, and one
 * whose link no other has was separated. Older projects, and what an older agent made, say nothing of it. Among clips
 * without a link two rules find the pairs:
 * - the app's own: a video clip X and an audio clip `X-sound`;
 * - any other video clip and audio clip of the same file at the same place:
 *   same media, start, source in and duration (an agent's vA and aA), one to one.
 *   An `X-sound` whose X is gone stays unlinked: it was another clip's sound.
 * The UI link id is `link-X`, X the picture; of a link the engine keeps, `linked-` and that.
 */
export function deriveLinks(all: EngineClip[]): Map<string, Id> {
  const links = new Map<string, Id>();
  const kept = new Map<string, string[]>();
  for (const c of all) if (c.link !== undefined) kept.set(c.link, [...(kept.get(c.link) ?? []), c.id]);
  for (const [link, ids] of kept) if (ids.length > 1) for (const id of ids) links.set(id, `linked-${link}`);
  const clips = all.filter((c) => c.link === undefined);
  const audio = new Set(clips.filter((c) => c.stream === "audio").map((c) => c.id));
  for (const c of clips) {
    if (c.stream !== "video" || !audio.has(soundIdFor(c.id))) continue;
    links.set(c.id, `link-${c.id}`);
    links.set(soundIdFor(c.id), `link-${c.id}`);
  }
  const place = (c: EngineClip) => [c.media, c.start, c.source_in, c.duration].join("|");
  const free = new Map<string, string[]>();
  for (const c of clips)
    if (c.stream === "audio" && !links.has(c.id) && !c.id.endsWith(SOUND_SUFFIX)) free.set(place(c), [...(free.get(place(c)) ?? []), c.id]);
  for (const c of clips) {
    if (c.stream !== "video" || links.has(c.id)) continue;
    const sound = free.get(place(c))?.shift();
    if (!sound) continue;
    links.set(c.id, `link-${c.id}`);
    links.set(sound, `link-${c.id}`);
  }
  return links;
}

/**
 * The end of the last layer that has a duration of its own (docs/moving-graphics.md): one without, or with one only in
 * its motion, doesn't make the timeline longer. 0 when there is none.
 */
/** What the film tells of a scene, from what the engine says is in it. Read raw, for a film can have thousands of layers. */
export function factsOf(s: EngineSequence, fps: Rational) {
  const clips = (s.clips ?? []).map((c) => ({ ...spanFrames(parseTime(c.start), parseTime(c.duration), fps), sound: c.stream === "audio" }));
  const end = clips.reduce((most, c) => Math.max(most, c.start + c.duration), graphicsEnd(s.layers, fps));
  type Raw = { kind?: string | null; start?: Time | null; duration?: Time | null; motion?: { start?: Time | null; duration?: Time | null } | null };
  const layers = ((s.layers ?? []) as Raw[]).map((l) => {
    const timed = l.start != null || l.duration != null ? l : (l.motion ?? {});
    const start = parseTime(timed.start ?? 0);
    const from = frameAt(start, fps);
    return { start: from, end: timed.duration == null ? Math.max(from + 1, end) : from + spanFrames(start, parseTime(timed.duration), fps).duration, text: ["text", "title"].includes(l.kind ?? "text") };
  });
  return { ...sceneFacts({ fps: toNumber(fps), clips, layers }), uses: [...new Set([...(s.clips ?? []).map((c) => c.media), ...mediaInLayers(s.layers)])] };
}

export function graphicsEnd(layers: unknown, fps: Rational): number {
  if (!Array.isArray(layers)) return 0;
  return (layers as { start?: Time; duration?: Time }[]).reduce((end, l) => {
    if (l.duration === undefined || l.duration === null) return end;
    const { start, duration } = spanFrames(parseTime(l.start ?? 0), parseTime(l.duration), fps);
    return Math.max(end, start + duration);
  }, 0);
}

/**
 * The frame a film ends at whose last sound goes on for less than a frame after the last picture, where that would make
 * one frame more: the engine lets the picture decide then (`timeline::end`). Nothing for every other film.
 */
export function pictureEnd(clips: readonly { stream: string; start: Time; duration: Time }[], layers: unknown, fps: Rational): number | undefined {
  const { end, cut } = filmEnd(clips, layers, fps);
  return cut ? framesIn(end, fps) : undefined;
}

/** The keys of these lanes that hang on a moment, `frame` saying which frame each is on. */
function tiedKeys(lanes: readonly { keys?: readonly { at: Time; on?: EngineTie }[] }[] | undefined, frame: (at: Time) => number): { tied?: Hangs[] } {
  const tied = (lanes ?? []).flatMap((l) => (l.keys ?? []).flatMap((k) => (k.on ? [{ at: frame(k.at), moment: k.on.moment }] : [])));
  // Two properties that change at once are one mark.
  const seen = tied.filter((t, i) => !tied.slice(0, i).some((u) => u.at === t.at && u.moment === t.moment));
  return seen.length ? { tied: seen } : {};
}

/** With the start of a sound that hangs on a moment. */
const withStart = ({ tied = [] }: { tied?: Hangs[] }, on: EngineTie | undefined): { tied?: Hangs[] } => (on || tied.length ? { tied: [...(on ? [{ at: 0, moment: on.moment }] : []), ...tied] } : {});

/** Levels come for so many seconds at a time (media_peaks): one that beats on and on has an hour of them. */
const LEVELS_S = 30;
export const madeUrl = (hash: string, seconds: number) => `tomada-sound:${hash}/${seconds}`;

/** A sound that is made, as a file would be. Its length is not in the project: see assetOf. */
function madeSound(c: EngineClip, s: NonNullable<EngineClip["sound"]>, fps: number): Made {
  const fastest = Math.max(...[c.speed ?? "1", ...(c.ramps ?? []).map((r) => r.to)].map((v) => Math.abs(toNumber(parseTime(v)))));
  const last = toNumber(parseTime(c.source_in)) + toNumber(parseTime(c.duration)) * fastest;
  const say = (v: unknown) => (typeof v === "number" ? String(Math.round(v * 100) / 100) : typeof v === "boolean" ? (v ? "On" : "Off") : typeof v === "string" ? spoken(v) : null);
  return {
    asset: { id: c.media, name: spoken(s.name) || "Sound", kind: "audio", duration: UNKNOWN_LENGTH, hasAudio: true, url: madeUrl(c.media, Math.max(1, Math.ceil(last / LEVELS_S)) * LEVELS_S), status: "ready", addedAt: 0 },
    fps,
    ...(s.start_on ? { startsOn: s.start_on.moment } : {}),
    params: Object.entries(s.params ?? {}).flatMap(([name, v]) => (say(v) === null ? [] : [{ name: spoken(name), value: say(v)! }])),
  };
}

/** The state's moments as the ruler shows them. `fileOf` names what a clip plays. */
export function momentsOf(moments: readonly EngineMoment[] | undefined, fps: Rational, fileOf: (clip: string) => string | undefined): Moment[] {
  const said = (f: EngineMoment["follows"]): string | undefined => {
    if (f == null) return undefined;
    // Said all the same: as one that follows nothing it could be moved by hand, and would lose what it follows.
    const unknown = "something this Tomada doesn’t know";
    if (typeof f !== "object" || !Object.values(f)[0]) return unknown;
    const of = (clip: string, how: string) => (fileOf(clip) ? ` ${how} ${fileOf(clip)}` : "");
    if ("word" in f) return `${f.word.edge === "end" ? "the end of " : ""}the word “${f.word.text}”${of(f.word.clip, "in")}`;
    if ("source" in f) return `a place${of(f.source.clip, "in") || " in a clip"}`;
    if ("cut" in f) return `the ${f.cut.edge}${of(f.cut.clip, "of") || " of a clip"}`;
    return unknown;
  };
  return (moments ?? [])
    .filter((m) => m.at != null)
    .map((m): Moment => {
      const follows = said(m.follows);
      const clip = follows && Object.values(m.follows!)[0]?.clip;
      return { id: m.id, at: frameAt(parseTime(m.at), fps), ...(follows ? { follows } : {}), ...(clip ? { clip } : {}), ...(m.lost ? { lost: true } : {}), ...(m.waits_for?.length ? { waits: true } : {}) };
    })
    .sort((a, b) => a.at - b.at);
}

/** What the state has on groups of layers. */
export function layerGroupsOf(groups: readonly EngineLayerGroup[] | undefined, fps: Rational): LayerGroup[] {
  // Not on whole frames: what a hand moves is turned back through what the group does between two of them.
  const exact = (t: Time) => Math.round(toNumber(parseTime(t)) * toNumber(fps) * 1e6) / 1e6;
  const percent = (property: string, v: EngineKeyValue): KeyValue => (property === "scale" && typeof v !== "number" ? { x: v.x * 100, y: v.y * 100 } : fromEngineValue(property, v));
  return (groups ?? []).map((g): LayerGroup => {
    const keyframes = (g.keyframes ?? []).filter((l) => l.keys.length).map(({ property, keys }) => ({ property, keys: keys.map((k) => ({ at: exact(k.at), value: percent(property, k.value), ease: k.ease ?? "linear" })) }) as KeyTrack);
    return { path: g.group, ...(g.hidden ? { hidden: true } : {}), ...(g.locked ? { locked: true } : {}), ...(g.anchor ? { anchor: g.anchor } : {}), ...(typeof g.follow?.clip === "string" ? { follows: g.follow.clip } : {}), ...(typeof g.follow?.scene === "string" ? { holds: { scene: g.follow.scene } } : {}), ...(keyframes.length ? { keyframes } : {}), ...tiedKeys(g.keyframes, (t) => frameAt(parseTime(t), fps)) };
  });
}

/** A number that counts, as a person sets it: from the first of its keys to the last. */
function countOf(text: string, { decimals = 0, value = 0, separator: by }: EngineNumber, keys: { at: Time; value?: unknown }[], fps: Rational): Count {
  const [first, last] = [keys[0], keys.at(-1)];
  const [from, to] = [first, last].map((k) => (k ? (k.value as number) : value)) as [number, number];
  return { ...around(text), from, to, takes: first && last ? toNumber(sub(parseTime(last.at), parseTime(first.at))) * toNumber(fps) : 0, decimals, separator: (Object.keys(SEPARATORS) as Separator[]).find((s) => SEPARATORS[s] === by) ?? "none" };
}

/** Effects that change what they are put on. */
const FILTERS = new Set(["blur", "colour_adjust", "glow", "soft_shadow", "green_screen", "grade"]);
/** "green_screen" as people say it. */
const spoken = (name: unknown) => String(name ?? "").replace(/[_-]+/g, " ").replace(/^./, (c) => c.toUpperCase());

/** What the engine paints a thing without a colour of its own. */
const BARE = "#dadada";
const hex = (c: unknown): string | undefined => (typeof c === "string" && /^#[0-9a-f]{6}$/i.test(c) ? c.toLowerCase() : undefined);

/** One thing in a 3D scene. */
function scenePart(id: string, p: RawPart | null, moves: boolean): ScenePart {
  const model = typeof p?.model === "string" ? p.model : undefined;
  const color = hex(p?.color) ?? (model ? undefined : BARE);
  const video = typeof p?.video?.media === "string" ? p.video.media : undefined;
  const painted = Object.entries(p?.materials ?? {}).flatMap(([name, m]): [string, string][] => (hex(m?.color) ? [[name, hex(m!.color)!]] : []));
  return {
    id,
    name: spoken(id),
    what: p?.word !== undefined ? `“${p.word}”` : model !== undefined ? "Model" : typeof p?.shape === "string" ? spoken(p.shape) : "Shape",
    ...(color ? { color } : {}),
    ...(moves ? { colorMoves: true as const } : {}),
    ...(video || typeof p?.picture === "string" ? { covered: true as const } : {}),
    ...(video ? { video, from: seconds((p!.video!.from as Time | undefined) ?? "0") } : {}),
    ...(model ? { model } : {}),
    ...(painted.length ? { painted: Object.fromEntries(painted) } : {}),
  };
}

/** Keys of these properties set a colour of a layer or of a part of a drawing. */
const PAINTS = ["color", "fill", "stroke"];

/** Whether a drawing is a character: it has poses, joints or shapes to change into. A line that only draws itself, as the curve of a graph, or changes its colour, is none. */
const jointed = ({ poses, parts }: RawFigure): boolean => Object.keys(poses ?? {}).length > 0 || Object.values(parts ?? {}).some((p) => !!p?.pivot || Object.keys(p?.shapes ?? {}).length > 0 || (p?.keyframes ?? []).some((k) => !["trim", ...PAINTS].includes(k.property)));

/** What a layer is besides text or a drawing, and what is in it. */
function madeOf(l: { id?: string; kind?: string | null; keyframes?: RawLane[]; scene?: RawScene; figure?: RawFigure | null; effects?: { id: string; effect: string; bypass?: boolean; params?: unknown }[]; blend?: string; paths?: unknown[]; motion?: unknown }): Partial<Layer> & Pick<Layer, "kind"> {
  const kind = l.kind ?? "text";
  const first = l.effects?.[0];
  const shared: Partial<Layer> = {
    ...(l.effects?.length ? { effects: l.effects.map((e) => ({ name: spoken(e.effect), ...(e.bypass ? { off: true as const } : {}) })) } : {}),
    ...(l.blend && l.blend !== "normal" ? { blend: l.blend } : {}),
  };
  // Keys of an effect, of a colour or of what is in a scene, which nothing else here shows.
  const lanes = l.keyframes?.filter((k) => laneKey(k) !== k.property || ["pose", ...PAINTS].includes(k.property)) ?? [];
  const text = kind === "text" || kind === "title";
  // A text's colour keys are told by themselves: see `colors`.
  const inside = text ? lanes.filter((k) => k.property !== "color") : lanes;
  const params = l.effects?.length || l.figure || inside.length ? { inside: JSON.stringify([l.effects, l.figure, inside]) } : {};
  if (text) return { kind: "text", ...shared, ...params };
  if (kind === "vector") {
    // ponytail: the state doesn't say that a layer is empty but for its effect. add_vector with an effect gives that the
    // layer's id; a shape given a filter of the project's own that way is called an effect too.
    const effect = first && first.id === l.id && !FILTERS.has(first.effect) && !l.paths?.length && !l.motion;
    // Joints and poses in a drawing (docs/figures.md of the engine).
    if (l.figure && jointed(l.figure)) {
      const poses = Object.keys(l.figure.poses ?? {}).map((name) => ({ name: spoken(name), what: "Pose" }));
      return { kind: "vector", what: "Character", ...shared, ...params, ...(poses.length ? { parts: poses } : {}) };
    }
    return { kind: "vector", ...(effect ? { what: "Effect" } : {}), ...shared, ...params };
  }
  if (kind === "scene") {
    const parts = Object.entries(l.scene?.parts ?? {}).map(([id, p]) => scenePart(id, p, lanes.some((k) => k.property === "scene" && k.param === `${id}.color`)));
    const shows = mediaInLayers([l]);
    return { kind: "scene", what: "3D scene", ...shared, inside: JSON.stringify([l.scene, l.effects, lanes]), ...(parts.length ? { parts } : {}), ...(shows.length ? { shows } : {}) };
  }
  // One this version doesn't know yet is there too, under its own name.
  const { id: _i, start: _s, duration: _d, start_on: _o, end_on: _n, keyframes: _k, hidden: _h, locked: _l, group: _g, blend: _b, below_track: _t, ...rest } = l as Record<string, unknown>;
  return { kind: "other", what: spoken(kind), ...shared, inside: JSON.stringify([rest, lanes]) };
}
interface RawScene {
  /** `video` shows a file of the project's media on a part (docs/scenes.md of the engine). */
  parts?: Record<string, RawPart | null>;
}
interface RawPart {
  word?: string;
  model?: string;
  shape?: unknown;
  color?: unknown;
  picture?: unknown;
  video?: { media?: unknown; from?: unknown } | null;
  materials?: Record<string, { color?: unknown } | null>;
}

/** The files of the project's media that layers show: those on the parts of 3D scenes. By their hashes, each once. */
export function mediaInLayers(layers: unknown): Id[] {
  if (!Array.isArray(layers)) return [];
  const all = (layers as ({ scene?: RawScene | null } | null)[]).flatMap((l) => Object.values(l?.scene?.parts ?? {}).map((p) => p?.video?.media));
  return [...new Set(all.filter((m) => typeof m === "string"))];
}

type RawKeys = Parameters<typeof tiedKeys>[0];

const hangsOn = (tie: EngineTie, fps: Rational) => ({ moment: tie.moment, by: Math.round(toNumber(parseTime(tie.offset ?? 0)) * toNumber(fps)) });

/** What each layer is of a graph, by what the engine lists: never by its name, which anyone can give. */
function graphParts(graphs: readonly EngineGraph[] | undefined): Map<string, { part: NonNullable<Layer["graph"]>; at?: { x: number; y: number } }> {
  const out: ReturnType<typeof graphParts> = new Map();
  for (const g of Array.isArray(graphs) ? (graphs as readonly EngineGraph[]) : []) {
    const all = { axes: g?.axes === undefined ? [] : [g.axes], curve: g?.curves, point: g?.points, value: g?.values, formula: g?.formulas, number: g?.numbers };
    for (const [part, ids] of Object.entries(all)) for (const id of Array.isArray(ids) ? ids : []) out.set(id, { part: part as NonNullable<Layer["graph"]>, ...(part === "curve" && Number.isFinite(g.frame?.x) && Number.isFinite(g.frame?.y) ? { at: g.frame! } : {}) });
  }
  return out;
}

/** The state's layers as the timeline shows them. One without a time of its own, or its motion's, is there to `end`. */
export function layersOf(layers: unknown, fps: Rational, end: number, groups: readonly LayerGroup[] = [], graphs?: readonly EngineGraph[]): Layer[] {
  const parts = graphParts(graphs);
  if (!Array.isArray(layers)) return [];
  type Raw = { id: string; kind?: string; text?: string; size_px?: number; tracking_px?: number; color?: string; x?: number; y?: number; opacity?: number; start?: Time; duration?: Time; below_track?: number; group?: string; hidden?: boolean; locked?: boolean; scale?: number | { x: number }; motion?: RawMotion; keyframes?: RawLane[]; number?: EngineNumber | null; word_times?: Time[]; start_on?: EngineTie; end_on?: EngineTie | null; follow?: { clip?: string; scene?: string } | null } & Parameters<typeof madeOf>[0];
  const read = (layers as Raw[]).map((whole): Layer => {
    // From a newer engine: what isn't of a shape known here is left out.
    const l: Raw = { ...whole, ...(whole.effects ? { effects: whole.effects.filter((e) => e && typeof e === "object") } : {}), ...(whole.keyframes || whole.figure ? { keyframes: lanesOf(whole).filter((k) => typeof k?.property === "string" && Array.isArray(k.keys)) } : {}) };
    const timed = l.start != null || l.duration != null ? l : (l.motion ?? {});
    const start = parseTime(timed.start ?? 0);
    const from = frameAt(start, fps);
    const animation = animationOf(l.motion, l.keyframes, start, { x: l.x ?? 0, y: l.y ?? 0 }, fps);
    // One key is a fixed value, not an animation; but the layer's own opacity isn't used while there is any.
    const lane = (property: string) => l.keyframes?.find((k) => laneKey(k) === property)?.keys ?? [];
    const made = madeOf(l);
    const part = parts.get(l.id);
    // It has no opacity but in keys: a single one is the value.
    const own = made.kind === "text" || made.kind === "vector";
    const seen = own ? l.opacity : lane("opacity").length === 1 ? (lane("opacity")[0]!.value as number) : 1;
    const fixed = lane("scale").length === 1 ? (lane("scale")[0]!.value as number | { x: number }) : 1;
    const placed = (typeof l.scale === "object" ? l.scale?.x : l.scale) ?? 1;
    const scale = placed * (typeof fixed === "object" ? fixed.x : fixed);
    const turn = lane("rotation").length === 1 ? (lane("rotation")[0]!.value as number) : 0;
    const count = l.number ? countOf(l.text ?? "", l.number, lane("number"), fps) : undefined;
    const path = lane("position").map((k) => k.value as { x: number; y: number });
    // While it has keys its own colour isn't used; one is a fixed colour.
    const colors = lane("color").map((k) => k.value).filter((v): v is string => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v));
    const color = colors.at(-1) ?? l.color;
    const keys = Object.fromEntries((["position", "scale", "rotation", "opacity", "color"] as const).filter((p) => lane(p).length > (p === "opacity" && own ? 0 : 1)).map((p) => [p, lane(p).map((k) => frameAt(add(start, parseTime(k.at)), fps))]));
    const duration = timed.duration == null ? null : parseTime(timed.duration);
    const moves = movesOf(l, duration, fps).map(({ from: a, to: b }): [number, number] => [from + a, from + b]);
    return {
      id: l.id,
      ...made,
      start: from,
      end: timed.duration != null ? from + spanFrames(start, parseTime(timed.duration), fps).duration : Math.max(from + 1, end),
      x: l.x ?? 0,
      y: l.y ?? 0,
      opacity: (seen ?? 1) * 100,
      ...(l.text !== undefined ? { words: count ? atRest(count) : l.text } : {}),
      ...(count ? { count } : {}),
      ...(l.word_times?.length ? { arrives: l.word_times.map((t) => toNumber(parseTime(t)) * toNumber(fps)) } : {}),
      ...(l.size_px !== undefined ? { size: l.size_px } : {}),
      ...(color !== undefined ? { color } : {}),
      ...(colors.length > 1 ? { colors } : {}),
      ...(l.below_track != null ? { belowTrack: l.below_track } : {}),
      ...(l.group ? { group: l.group } : {}),
      ...(l.hidden ? { hidden: true } : {}),
      ...(l.locked ? { locked: true } : {}),
      ...(l.tracking_px ? { tracking: l.tracking_px } : {}),
      ...(scale !== 1 ? { scale: scale * 100 } : {}),
      ...(placed !== 1 ? { placed } : {}),
      ...(turn ? { turn } : {}),
      ...(path.length ? { path } : {}),
      ...(timed.duration == null ? { open: true as const } : {}),
      ...(Object.keys(keys).length ? { keys } : {}),
      ...(moves.length ? { moves } : {}),
      ...(animation.length ? { animation } : {}),
      ...(part ? { graph: part.part } : {}),
      ...(part?.at ? { graphFrom: { x: part.at.x - (l.x ?? 0), y: part.at.y - (l.y ?? 0) } } : {}),
      ...(typeof l.follow?.clip === "string" ? { follows: l.follow.clip } : {}),
      ...(typeof l.follow?.scene === "string" ? { holds: { scene: l.follow.scene } } : {}),
      ...(l.start_on ? { startsOn: hangsOn(l.start_on, fps) } : {}),
      ...(l.end_on ? { endsOn: hangsOn(l.end_on, fps) } : {}),
      ...tiedKeys(l.keyframes as RawKeys, (t) => frameAt(add(start, parseTime(t)), fps)),
    };
  });
  return groups.length ? withGroups(read, groups) : read;
}

const inFrames = (t: Time, fps: Rational) => toNumber(mul(parseTime(t), fps));

export function toSequence(timeline: EngineTimeline, canvas: { width: number; height: number }, fps: Rational, name?: string): Sequence {
  let maxVideo = 0;
  let maxAudio = 0;
  for (const c of timeline.clips) {
    if (c.stream === "video") maxVideo = Math.max(maxVideo, c.track);
    else maxAudio = Math.max(maxAudio, c.track);
  }
  const settings = new Map((timeline.audio_tracks ?? []).map((t) => [t.track, t]));
  for (const t of settings.keys()) maxAudio = Math.max(maxAudio, t);
  const pictures = new Map((timeline.video_tracks ?? []).map((t) => [t.track, t]));
  for (const t of pictures.keys()) maxVideo = Math.max(maxVideo, t);

  const tracks: Track[] = [];
  for (let k = maxVideo; k >= 0; k--) tracks.push({ ...track(trackId("video", k), "video", "video", false, false), hidden: !!pictures.get(k)?.hidden, locked: !!pictures.get(k)?.locked });
  for (let k = 0; k <= maxAudio; k++) {
    const s = settings.get(k);
    // A solo an older client stored is shown as stale, not previewed: 0.17+ leaves it out of every mix, and preview
    // equals export. Turning it off clears it in the engine (see "track" in toEngineOps); a new solo stays the app's.
    const t = track(trackId("audio", k), s?.role ?? "audio", "audio", s?.muted ?? false, s?.solo ?? false);
    if (s?.gain_db) t.gainDb = s.gain_db;
    if (s?.locked) t.locked = true;
    if (s?.duck) t.duck = { by: s.duck.by, depthDb: s.duck.depth_db, attack: seconds(s.duck.attack), recovery: seconds(s.duck.recovery) };
    tracks.push(t);
  }

  const links = deriveLinks(timeline.clips);
  const clips: Clip[] = timeline.clips.map((c) => {
    const span = spanFrames(parseTime(c.start), parseTime(c.duration), fps);
    const link = links.get(c.id);
    return {
      id: c.id,
      trackId: trackId(c.stream, c.track),
      assetId: c.media,
      start: span.start,
      // A picture's is a clock for its effects (0.49.0), not a place in a file.
      // At another speed a part of a frame here is several on the timeline: kept as it is.
      sourceIn: c.still ? 0 : c.speed !== undefined || c.ramps?.length ? toNumber(mul(parseTime(c.source_in), fps)) : frameAt(parseTime(c.source_in), fps),
      duration: span.duration,
      ...(c.still ? { still: true as const } : {}),
      ...(c.speed !== undefined ? { speed: toNumber(parseTime(c.speed)) } : {}),
      ...(c.ramps?.length ? { ramps: c.ramps.map((r) => ({ at: inFrames(r.at, fps), duration: inFrames(r.duration, fps), to: toNumber(parseTime(r.to)), from: inFrames(r.from, fps) })) } : {}),
      ...(link ? { linkId: link } : {}),
      ...(c.group !== undefined ? { group: c.group } : {}),
      ...placement(c),
      ...(c.clear ? { clear: true as const } : {}),
      // A mask, or an effect file, can leave parts of the picture see-through.
      ...(c.stream === "video" && (c.clear || c.mask || c.effects?.some((e) => !e.bypass && e.effect !== "blur")) ? { seeThrough: true as const } : {}),
      ...(c.effects?.length ? { effects: c.effects.map(({ id, effect, radius, bypass }) => ({ id, effect, radius: radius ?? 0, ...(bypass ? { bypass: true as const } : {}) })) } : {}),
      ...(keyTracks(c, fps).length ? { keyframes: keyTracks(c, fps) } : {}),
      ...(c.sound ? { made: madeSound(c, c.sound, toNumber(fps)) } : {}),
      ...(sceneIn(c.media) === undefined ? {} : { scene: { id: sceneIn(c.media)! } }),
      ...withStart(tiedKeys(c.keyframes, (t) => keyFrame(c.start, t, fps)), c.sound?.start_on),
      ...(c.stream === "audio" ? { levels: levelsOf(c) } : {}),
    };
  });
  const frame: FrameSettings = { width: canvas.width, height: canvas.height, backdrop: BACKDROP };
  return {
    fps: toNumber(fps),
    rate: timeline.frame_rate,
    audioRate: timeline.audio_rate,
    frame,
    tracks,
    clips,
    ...(timeline.master_gain_db ? { masterGainDb: timeline.master_gain_db } : {}),
    ...(timeline.target_duration !== undefined ? { target: seconds(timeline.target_duration) } : {}),
    ...(name !== undefined ? { title: name } : {}),
    ...(timeline.transitions?.length
      ? {
          transitions: timeline.transitions.map((t) => ({
            id: t.id,
            transition: t.transition,
            from: t.from,
            to: t.to,
            before: frameAt(parseTime(t.before), fps),
            after: frameAt(parseTime(t.after), fps),
          })),
        }
      : {}),
    ...(timeline.captions ? { captions: captionsFromEngine(timeline.captions, fps) } : {}),
  };
}

/* Captions (contract 0.35.0, docs/captions.md): cues are exact seconds there and frames here. */

/** The font the engine draws captions in when a style names none. */
const BUNDLED_FONT = DEFAULT_CAPTION_STYLE.font;

/** An engine style as the app's fields; the bundled font is the app's "DM Sans", an imported one stays its hash. */
function styleFromEngine(s: EngineCaptionStyle | undefined): Partial<CaptionStyle> {
  const { outline_color: outlineColor, outline_width: outline, ...rest } = s ?? {};
  return Object.fromEntries(Object.entries({ ...rest, outlineColor, outline }).filter(([, v]) => v !== undefined)) as Partial<CaptionStyle>;
}

/** The frame each word of a cue is spoken from. Times that aren't one for each word count as none, as in the engine. */
function wordsFromEngine(q: EngineCue, fps: Rational): { words: number[] } {
  const start = parseTime(q.start);
  const from = frameAt(start, fps);
  const known = q.words?.length && q.words.length === captionWords(q.text).length ? q.words.map(parseTime) : guessedStarts(q.text, toNumber(parseTime(q.end)) - toNumber(start)).map((s) => rational(BigInt(Math.round(s * 1000)), 1000n));
  return { words: known.map((w) => frameAt(add(start, w), fps) - from) };
}

/**
 * The caption track as the app holds it. A cue shows on the frames whose start is in its `start .. end`, so both
 * edges round up to frames, as the engine's first_frame and end_frame do.
 */
export function captionsFromEngine(c: EngineCaptions, fps: Rational): CaptionTrack {
  return {
    id: "cc",
    cues: c.cues.map((q): Cue => ({
      ...wordsFromEngine(q, fps),
      id: q.id ?? "",
      start: frameAt(parseTime(q.start), fps),
      end: frameAt(parseTime(q.end), fps),
      text: q.text,
      ...(q.heard !== undefined ? { heard: q.heard } : {}),
      ...(q.style && Object.keys(q.style).length ? { style: styleFromEngine(q.style) } : {}),
      ...(q.group !== undefined ? { group: q.group } : {}),
    })),
    style: { ...DEFAULT_CAPTION_STYLE, ...styleFromEngine(c.style) },
    ...(c.hidden ? { hidden: true } : {}),
    ...(c.locked ? { locked: true } : {}),
    ...(c.source ? { source: { trackId: trackId("audio", c.source.track), stamp: c.source.stamp } } : {}),
  };
}

/**
 * Style fields for the engine. The bundled font is the engine's default and is left out; another font must be one
 * imported into the project (a media hash), as the engine draws nothing else.
 */
function styleToEngine(s: Partial<CaptionStyle>, ctx: EditContext): EngineCaptionStyle {
  const { font, outlineColor, outline, ...rest } = s;
  if (font !== undefined && font !== BUNDLED_FONT && !ctx.media.has(font)) throw unsupported(CAPTION_FONT);
  return { ...rest, ...(outlineColor === undefined ? {} : { outline_color: outlineColor }), ...(outline === undefined ? {} : { outline_width: outline }), ...(font !== undefined && font !== BUNDLED_FONT ? { font } : {}) };
}

export const CAPTION_FONT_CUE = "One caption can’t use DM Sans while all captions use an imported font. Set DM Sans for all captions instead.";

export const CAPTION_LOOK = "This Tomada’s engine is too old for a colour or an outline of captions. Update Tomada.";

export const CAPTION_FONT = "The engine draws captions in DM Sans for now. Other fonts need importing, which isn’t built yet.";

/** What 0.50.0 added to a style. */
const LOOK = [["color", "color"], ["outlineColor", "outline_color"], ["outline", "outline_width"]] as const;
/** The track's style without what of that is as it begins: an older engine refuses an edit that says it. */
function plainly(style: CaptionStyle): Partial<CaptionStyle> {
  const out: Partial<CaptionStyle> = { ...style };
  for (const [key] of LOOK) if (style[key] === DEFAULT_CAPTION_STYLE[key]) delete out[key];
  if (style.look === "none") delete out.look;
  return out;
}

/** A cue's style, left out when it has no field: the engine refuses an empty one. */
const cueStyle = (s: EngineCaptionStyle | undefined) => (s && Object.keys(s).length ? { style: s } : {});

/** A caption's times, and where they are as they were, the engine's own: these can lie between two frames, and its words count from them. */
function cueTimes(q: Cue, ctx: EditContext): { start: Time; end: Time } {
  const was = ctx.cues?.find((c) => c.id === q.id);
  const [start, end] = [framesToTime(q.start, ctx.fps), framesToTime(q.end, ctx.fps)];
  if (!was) return { start, end };
  return { start: frameAt(parseTime(was.start), ctx.fps) === q.start ? was.start : start, end: frameAt(parseTime(was.end), ctx.fps) === q.end ? was.end : end };
}

/** When the words of a caption made here from speech were spoken. One the engine has keeps its own, which are finer: it isn't told. */
function newWords(q: Cue, ctx: EditContext): { words?: Time[] } {
  if (!ctx.spokenWord || !q.words || ctx.cues?.some((c) => c.id === q.id) || captionWords(q.text).length !== q.words.length) return {};
  // Each while the caption is there.
  return { words: q.words.map((w) => framesToTime(Math.min(w, q.end - q.start - 1), ctx.fps)) };
}

function captionsToEngine(t: CaptionTrack, ctx: EditContext): EngineCaptions {
  const source = t.source && parseTrackId(t.source.trackId);
  return {
    cues: t.cues.map((q): EngineCue => ({
      id: q.id,
      ...cueTimes(q, ctx),
      text: q.text,
      ...(q.heard !== undefined ? { heard: q.heard } : {}),
      ...cueStyle(q.style && styleToEngine(q.style, ctx)),
      ...(q.group !== undefined ? { group: q.group } : {}),
      ...newWords(q, ctx),
    })),
    style: styleToEngine(plainly(t.style), ctx),
    ...(t.hidden ? { hidden: true } : {}),
    ...(t.locked ? { locked: true } : {}),
    ...(source && source.stream === "audio" && t.source ? { source: { track: source.track, stamp: t.source.stamp } } : {}),
  };
}

/** Seconds as an exact engine time, to the millisecond: 30 -> "30", 2.5 -> "5/2". */
export function secondsTime(s: number): Time {
  const ms = Math.round(s * 1000);
  const g = (a: number, b: number): number => (b ? g(b, a % b) : a);
  const d = g(ms, 1000);
  return 1000 / d === 1 ? String(ms / d) : `${ms / d}/${1000 / d}`;
}

const seconds = (t: string | undefined) => (t === undefined ? 0 : toNumber(parseTime(t)));

/** A sound clip's level changes, fades and gain in seconds, for the preview mix (domain/mix.ts). */
export function levelsOf(c: EngineClip): ClipLevels {
  const keys = c.keyframes?.find((l) => l.property === "gain")?.keys;
  return {
    gains: (c.gains ?? []).map((g) => ({ id: g.id, offset: seconds(g.offset), duration: seconds(g.duration), gainDb: g.gain_db, ramp: seconds(g.ramp) })),
    fadeIn: seconds(c.fade_in),
    fadeOut: seconds(c.fade_out),
    gainDb: c.gain_db ?? 0,
    ...(keys?.length ? { keys: keys.map((k) => ({ at: seconds(k.at), db: k.value as number, ease: k.ease })) } : {}),
  };
}

/**
 * The engine's transform and framing (0.14.0) in the app's terms. The app changes
 * them one value at a time (see valueOps); props stays unsupported. Scale and opacity
 * become percentages; "stretch" is the engine default and is left out.
 */
/**
 * % <-> 0–1 without float residue: 33.3 / 100 is 0.33299999999999996 in a double; 15 significant digits gives 0.333
 * back, and 0.333 * 100 gives 33.3. A double holds 15 of them exactly, so no value the app writes changes.
 */
export const fromPercent = (v: number) => +(v / 100).toPrecision(15);
export const toPercent = (v: number) => +(v * 100).toPrecision(15);

export function placement(c: EngineClip): Pick<Clip, "transform" | "framing"> {
  const out: Pick<Clip, "transform" | "framing"> = {};
  const t = c.transform;
  if (t) {
    const tr: Partial<Transform> = {};
    if (t.x !== undefined) tr.x = t.x;
    if (t.y !== undefined) tr.y = t.y;
    if (t.scale !== undefined) tr.scale = toPercent(t.scale);
    if (t.rotation !== undefined) tr.rotation = t.rotation;
    if (t.opacity !== undefined) tr.opacity = toPercent(t.opacity);
    if (Object.keys(tr).length) out.transform = tr;
  }
  if (c.framing === "fit" || c.framing === "fill") out.framing = c.framing; // stretch is the default, left out
  return out;
}

/**
 * Usable source length in sequence frames, from source time 0 (the file's own
 * clock, as source_in counts it). A video with sound uses the shorter of the
 * two, so a linked insert of the whole asset fits both streams. Rounded down.
 */
/** How long a new clip of an image is, in seconds. */
export const STILL_S = 5;

export function mediaFrames(m: EngineMedia, fps: Rational): number {
  if (m.video?.still) return Math.round(STILL_S * toNumber(fps));
  const ends = [m.video?.end, m.audio?.end].filter((e): e is string => e !== undefined).map(parseTime);
  if (ends.length === 0) return 0;
  const shortest = ends.reduce((a, b) => (sub(a, b).n < 0n ? a : b));
  return framesIn(shortest, fps);
}

export interface MediaOptions {
  /** Playable URL for an absolute path, from the host. */
  mediaUrl?: (absolutePath: string) => string | undefined;
  /** False when the host knows the file is gone. Undefined: not checked. */
  present?: boolean;
  /** A file is there under its name, but not this one. */
  other?: true;
  /** The user's answer about a file outside the workspace. */
  answer?: { state: "ask" | "refused" | "blocked" | "looking" | "ready" | "missing"; network: boolean };
  addedAt: number;
  root: string;
}

/**
 * Why media outside the workspace folder is a problem here: the app's engines (its own and the export one) are
 * started with that one root, so neither preview nor export can read it. Agents' engines may have more roots; the
 * app's aren't widened to match (a founder decision for later).
 */
/** Export only: the export engine still has the one root. Preview reads outside files the host allowed one by one. */
export const exportOutsideRoot = (root: string) => `Export in this app can’t read files outside ${root}. Choose Copy into workspace in Media to use it.`;

export const outsideRoot = (root: string) => `Preview and export in this app can’t read files outside ${root}. Choose Copy into workspace in Media to use it.`;

export function toMediaAsset(m: EngineMedia, fps: Rational, o: MediaOptions): MediaAsset {
  const abs = mediaPath(o.root, m.path);
  // The engine reads files in any of its roots; preview reads only the workspace folder (the asset scope), so a
  // file outside it would be refused by the viewer while showing ready. Say so instead.
  const outside = outsideWorkspace(o.root, m.path);
  const opened = o.answer?.state === "ready";
  const looking = o.answer?.state === "looking";
  const status = o.present === false ? "missing" : looking ? "analyzing" : outside && !opened ? "noPreview" : "ready";
  // Only a file the app may look at has a URL: asking for it is a look.
  const url = outside && !opened ? undefined : o.mediaUrl?.(abs);
  const asks = status === "noPreview" && o.answer && o.answer.state !== "blocked" ? { path: abs, network: o.answer.network, refused: o.answer.state === "refused" } : undefined;
  const statusDetail =
    status === "missing" && o.other
      ? `The file at ${stripVerbatim(m.path)} is another one with the same name. Put this one back, or choose Locate… to show where it is now.`
      : status === "missing"
      ? `Not found at ${stripVerbatim(m.path)}. Put it back, or choose Locate… to show where it is now.`
      : asks
        ? `It’s outside this project’s folder${asks.network ? ", on another computer" : ""}, at ${abs}. Choose Allow in Media to use it.`
        : status === "noPreview"
        ? outsideRoot(stripVerbatim(o.root))
        : undefined;
  return {
    id: m.hash,
    name: m.name,
    kind: m.video?.still ? "image" : m.video ? "video" : "audio",
    duration: Math.max(1, mediaFrames(m, fps)),
    ...(m.video ? { width: m.video.width, height: m.video.height } : {}),
    hasAudio: m.audio !== undefined,
    ...(m.video?.still?.clear ? { clear: true as const } : {}),
    ...(m.video?.codec || m.audio?.codec
      ? { codecs: { ...(m.video?.codec ? { video: m.video.codec } : {}), ...(m.audio?.codec ? { audio: m.audio.codec } : {}) } }
      : {}),
    ...(url ? { url } : {}),
    status,
    ...(statusDetail ? { statusDetail } : {}),
    ...(outside ? { outside: true as const } : {}),
    ...(asks ? { asks } : {}),
    ...(looking ? { looking: true as const } : {}),
    addedAt: o.addedAt,
  };
}

/* ------------------------------------------------------------------ edits */

/** One effect op as the engine's add_effect / update_effect / remove_effect (group 17 contract preview). */
export function effectOp(op: Extract<EditOp, { type: "addEffect" | "updateEffect" | "removeEffect" }>): EngineOp {
  switch (op.type) {
    case "addEffect": {
      const { id, effect, radius } = op.effect;
      return { op: "add_effect", clip: op.clipId, effect, radius, id, ...(op.index !== undefined ? { index: op.index } : {}) };
    }
    case "updateEffect":
      return { op: "update_effect", clip: op.clipId, id: op.id, ...op.patch };
    case "removeEffect":
      return { op: "remove_effect", clip: op.clipId, id: op.id };
  }
}

/** One transition op as the engine's add_transition / update_transition / remove_transition; sides become exact times. */
export function transitionOp(op: Extract<EditOp, { type: "addTransition" | "updateTransition" | "removeTransition" }>, fps: Rational): EngineOp {
  const t = (frames: number) => framesToTime(frames, fps);
  switch (op.type) {
    case "addTransition": {
      const { id, transition, from, to, before, after } = op.transition;
      return { op: "add_transition", transition, from, to, before: t(before), after: t(after), id };
    }
    case "updateTransition":
      return {
        op: "update_transition",
        id: op.id,
        ...(op.patch.before !== undefined ? { before: t(op.patch.before) } : {}),
        ...(op.patch.after !== undefined ? { after: t(op.patch.after) } : {}),
      };
    case "removeTransition":
      return { op: "remove_transition", id: op.id };
  }
}

/* Keyframes (contract 0.31.0): `at` is seconds on the clip; scale and opacity are 0–1 there and % in the app. */

const PERCENT = new Set(["scale", "opacity"]);
const toEngineValue = (t: KeyTarget, v: KeyValue): EngineKeyValue => (typeof v === "number" && PERCENT.has(t.property) ? fromPercent(v) : v);
const fromEngineValue = (property: string, v: EngineKeyValue): KeyValue => (typeof v === "number" && PERCENT.has(property) ? toPercent(v) : v);

/** A clip's key lanes as the app's tracks, empty ones left out, and those the app has no controls for: an effect file's params (one can be called "radius" too), a mask's, and a sound's level, which is in levelsOf. */
export function keyTracks(c: EngineClip, fps: Rational): KeyTrack[] {
  const blur = (id: unknown) => c.effects?.some((e) => e.id === id && e.effect === "blur");
  return (c.keyframes ?? []).filter((l) => l.keys.length && l.property !== "mask" && l.property !== "gain" && (l.property !== "effect" || (l.param === "radius" && blur(l.effect)))).map(({ property, effect, param, keys }) => ({
    property,
    ...(property === "effect" ? { effect, param } : {}),
    keys: keys.map((k) => ({ at: keyFrame(c.start, k.at, fps), value: fromEngineValue(property, k.value), ease: k.ease })),
  }) as KeyTrack);
}

/** The frame of the film a clip's key first counts in, from the one the clip begins in: a clip can begin between two frames. */
const keyFrame = (start: Time, at: Time, fps: Rational) => frameAt(add(parseTime(start), parseTime(at)), fps) - frameAt(parseTime(start), fps);

/** The engine's lane for a key target; sound and text properties have none. */
export function laneOf(t: KeyTarget): EngineLaneRef {
  if (t.property === "effect") return { property: "effect", effect: t.effect, param: t.param };
  if (t.property === "volume" || t.property === "size") throw unsupported("The engine has no keys for sound or text yet.");
  return { property: t.property };
}

/** A caption's own times, `by` frames on. */
const moved = (q: EngineCue, by: number, fps: Rational) => {
  const go = (t: Time) => formatTime(add(parseTime(t), frameTime(by, fps)));
  return { start: go(q.start), end: go(q.end) };
};

/**
 * The time of a key as the engine has it: at another speed keys stand between frames, and are shown on the next one. Any
 * other time is the frame's.
 */
function keyTime(ctx: EditContext, clip: Id, t: KeyTarget, frame: number): Time {
  const lane = laneOf(t);
  const c = ctx.clips.get(clip);
  const keys = c?.keyframes?.find((l) => l.property === lane.property && l.effect === lane.effect && l.param === lane.param)?.keys;
  return keys?.find((k) => keyFrame(c!.start, k.at, ctx.fps) === frame)?.at ?? framesToTime(frame, ctx.fps);
}

/**
 * A Properties value as engine ops, one clip at a time: a key at that frame while the property has keys, else its
 * static value (set_transform, or update_effect for a radius). A clip it doesn't change sends nothing, as the
 * engine refuses an op that changes nothing.
 */
function valueOps(op: Extract<EditOp, { type: "value" }>, ctx: EditContext): EngineOp[] {
  const lane = laneOf(op.target);
  const t = op.target;
  return op.clipIds.flatMap((id): EngineOp[] => {
    const before = ctx.seq.clips.find((c) => c.id === id);
    if (!before) throw new EngineError("not_found", "That clip isn’t in the project any more.");
    const after = editValue(before, t, op.value, op.frame, op.axis);
    if (keyframesOf(before, t).length) {
      const at = typedKey(before, t, op.frame);
      const was = keyframesOf(before, t).find((k) => k.at === at);
      const key = keyframesOf(after, t).find((k) => k.at === at)!;
      if (was && JSON.stringify(was.value) === JSON.stringify(key.value)) return [];
      return [{ op: "set_keyframe", clip: id, ...lane, at: keyTime(ctx, id, t, at), value: toEngineValue(t, key.value), ...(was || key.ease === "linear" ? {} : { ease: key.ease }) }];
    }
    if (t.property === "effect") {
      const radius = effectOfTarget(after, t)?.radius;
      return radius === undefined || radius === effectOfTarget(before, t)?.radius ? [] : [{ op: "update_effect", clip: id, id: t.effect, radius }];
    }
    if (t.property === "position") {
      const [a, b] = [basePosition(before), basePosition(after)];
      return a.x === b.x && a.y === b.y ? [] : [{ op: "set_transform", clip: id, x: b.x, y: b.y }];
    }
    const [a, b] = [baseValue(before, t), baseValue(after, t)];
    return a === b ? [] : [{ op: "set_transform", clip: id, [t.property]: toEngineValue(t, b) as number }];
  });
}

/**
 * Transform Reset as one edit: set_transform back to the defaults for the fields that differ, and clear_keyframes
 * for each keyed transform lane. Framing stays, as resetSection keeps it. Sound and text have nothing to reset.
 */
function resetOps(op: Extract<EditOp, { type: "reset" }>, ctx: EditContext): EngineOp[] {
  if (op.section !== "transform") throw unsupported("The engine has no per-clip sound or text settings yet.");
  return op.clipIds.flatMap((id): EngineOp[] => {
    const c = ctx.seq.clips.find((x) => x.id === id);
    if (!c) throw new EngineError("not_found", "That clip isn’t in the project any more.");
    const now = transformOf(c);
    const back: Partial<Record<keyof typeof DEFAULT_TRANSFORM, number>> = {};
    for (const k of Object.keys(DEFAULT_TRANSFORM) as (keyof typeof DEFAULT_TRANSFORM)[]) {
      if (now[k] !== DEFAULT_TRANSFORM[k]) back[k] = PERCENT.has(k) ? fromPercent(DEFAULT_TRANSFORM[k]) : DEFAULT_TRANSFORM[k];
    }
    const lanes = (c.keyframes ?? []).filter((t) => t.keys.length && (t.property === "position" || t.property === "scale" || t.property === "rotation" || t.property === "opacity"));
    return [
      ...(Object.keys(back).length ? [{ op: "set_transform" as const, clip: id, ...back }] : []),
      ...lanes.map((t): EngineOp => ({ op: "clear_keyframes", clip: id, ...laneOf(t) })),
    ];
  });
}

/** Until the engine stores it (contract 0.41). */
export const LAYER_STATE = "This Tomada’s engine can’t hide or lock text and graphics yet.";

/** Reasons shown for edits the engine can't do. */
export const LINKS = "This Tomada’s engine is too old to keep which clips belong together. Update Tomada.";

export const CLIP_SPEED = "This Tomada’s engine is too old to change the speed of a clip. Update Tomada.";

export const HELD_KEYS = "This Tomada’s engine is too old for keys that hold. Update Tomada.";

export const CLIP_GROUPS = "This Tomada’s engine is too old for groups with clips in them. Update Tomada.";

export const UNSUPPORTED_EDITS: Partial<Record<EditOp["type"], string>> = {
  props: "The engine has no per-clip sound or text settings yet.",
  frame: "The engine fixes the frame size when the project is made, and its backdrop is an image.",
};

/**
 * Why the engine can't delete this row, or null. Engine tracks are numbered and
 * exist while clips are on them, with no renumbering: removing the clips of the
 * top picture track or the bottom sound track removes that row, but a track
 * between others would leave a gap the engine can't close.
 */
export function removeTrackUnsupported(seq: Sequence, trackId: Id): string | null {
  const ref = parseTrackId(trackId);
  if (!ref) return "That track isn’t in the project any more.";
  const same = seq.tracks.map((t) => parseTrackId(t.id)).filter((r): r is TrackRef => r !== null && r.stream === ref.stream);
  const last = Math.max(...same.map((r) => r.track));
  if (ref.track !== last) return "The engine can’t remove a track between others yet";
  const t = seq.tracks.find((x) => x.id === trackId);
  // Sound settings live on the engine track and would keep the row after its clips are gone.
  if (t && ref.stream === "audio" && (t.muted || t.role !== "audio" || (t.gainDb ?? 0) !== 0)) {
    return `The engine keeps ${t.ref}’s mute, level and role. Set them back to the defaults first.`;
  }
  return null;
}

export interface EditContext {
  seq: Sequence;
  clips: Map<string, EngineClip>;
  media: Map<string, EngineMedia>;
  fps: Rational;
  /** The captions as the engine has them, between frames as they may be. */
  cues?: readonly EngineCue[];
  /** The rest of the engine's state: its layers. */
  state?: Record<string, unknown>;
  /** Audio tracks the engine itself holds soloed (a legacy solo another client stored). */
  storedSolo?: ReadonlySet<Id>;
  /** The engine stores hide and lock (contract 0.41); an older one leaves a track's to this client, for the session. */
  keepsState?: boolean;
  /** The engine keeps which clips belong together (0.50.0). */
  keepsLinks?: boolean;
  /** The engine has set_speed (0.51.0). */
  setsSpeed?: boolean;
  /** Captions can follow the voice (0.72.0). */
  spokenWord?: boolean;
  /** Its groups can hold clips and captions (0.52.0). */
  groupsClips?: boolean;
}

/** The audio tracks an engine timeline stores as soloed. */
export const storedSolos = (timeline: EngineTimeline): Set<Id> =>
  new Set((timeline.audio_tracks ?? []).filter((t) => t.solo).map((t) => trackId("audio", t.track)));

const LOCAL_KEYS = ["hidden", "locked", "soloed", "color"] as const;
/**
 * Track settings the engine doesn't store: kept by the client for the session only. Hide and lock are the engine's since 0.41. `undefined` in a patch
 * drops the setting, so the engine's value shows again.
 */
export type LocalTrack = { [K in (typeof LOCAL_KEYS)[number]]?: Track[K] | undefined };

/** What one UI edit becomes: engine ops for one edit_apply, plus session-only track settings. */
export interface EditPlan {
  /** Clip ids in use, so new ids (from a split) don't collide. */
  taken: Set<string>;
  local: Map<Id, LocalTrack>;
  /** UI link id -> engine id of the picture clip inserted with it in this edit. */
  pictureFor: Map<Id, string>;
  /** Rows added earlier in this edit: the client's track id -> its engine track id ("V3"). */
  rows: Map<Id, string>;
  /** In an edit of several: how far each clip goes in all. */
  moved?: ReadonlyMap<Id, number>;
}

export const newPlan = (ctx: EditContext): EditPlan => ({ taken: new Set(ctx.clips.keys()), local: new Map(), pictureFor: new Map(), rows: new Map() });

/** A track id from the UI, resolving rows added earlier in the same edit. */
const trackRef = (plan: EditPlan, id: Id): TrackRef | null => parseTrackId(plan.rows.get(id) ?? id);

/**
 * Resolve the session-held track settings over the engine's: a held value wins, otherwise the engine's
 * (the engine stores none of them; its legacy solo only marks `storedSolo`). Safe to call again on an already-resolved sequence.
 */
export function withLocalTracks(seq: Sequence, local: Map<Id, LocalTrack> | undefined, storedSolo: ReadonlySet<Id> = new Set(), keepsState = false): Sequence {
  return {
    ...seq,
    tracks: seq.tracks.map((t) => {
      const l = local?.get(t.id) ?? {};
      const { storedSolo: _stale, ...rest } = t;
      return { ...rest, hidden: l.hidden ?? (keepsState && t.hidden), locked: l.locked ?? (keepsState && t.locked), color: l.color ?? null, soloed: l.soloed ?? false, ...(storedSolo.has(t.id) ? { storedSolo: true as const } : {}) };
    }),
  };
}

const defined = (l: LocalTrack | undefined): LocalTrack =>
  Object.fromEntries(Object.entries(l ?? {}).filter(([, v]) => v !== undefined)) as LocalTrack;

/** Apply a plan's patch to the session's held settings; `undefined` drops a setting, and an empty entry goes. */
export function mergeLocal(local: Map<Id, LocalTrack>, patch: Map<Id, LocalTrack>) {
  for (const [id, v] of patch) {
    const next = defined({ ...local.get(id), ...v });
    for (const k of LOCAL_KEYS) if (k in v && v[k] === undefined) delete next[k];
    if (Object.keys(next).length) local.set(id, next);
    else local.delete(id);
  }
}

const ENGINE_ID = /^[A-Za-z0-9_-]{1,64}$/;

const unsupported = (message: string) => new EngineError("unsupported", message);
const invalid = (message: string) => new EngineError("invalid_op", message);

function clipOf(ctx: EditContext, id: Id): EngineClip {
  const c = ctx.clips.get(id);
  if (!c) throw new EngineError("not_found", "That clip isn’t in the project any more.");
  return c;
}

/**
 * Translate one UI edit into engine ops for a single edit_apply. Throws an
 * EngineError (unsupported or invalid_op) instead of approximating. A batch
 * is flattened into one list: the engine applies it all or nothing.
 */
export function toEngineOps(op: EditOp, ctx: EditContext, plan: EditPlan = newPlan(ctx)): EngineOp[] {
  return ctx.keepsLinks ? forPairs(opsFor(op, ctx, plan), ctx) : opsFor(op, ctx, plan);
}

/** What an op does to a clip, for telling whether its partner has the same done to it in the same edit. */
function deedOf(o: EngineOp): string | undefined {
  if (o.op === "move_clip" || o.op === "remove_clip") return o.op;
  if (o.op === "trim_clip") return `trim ${o.edge}`;
  return o.op === "split_clip" ? "split" : undefined;
}

/**
 * An edit of the app names every clip it is for, and the engine would take a partner along that isn't named (one on a
 * locked track, say): such an op says that it is for its clip alone. A split only when the partner is under the cut too:
 * of one that isn't, the engine knows which half it goes on with. A pair only this client worked out is put down as one
 * first: once its clips are elsewhere nothing else would tell.
 */
function forPairs(ops: EngineOp[], ctx: EditContext): EngineOp[] {
  const ui = new Map(ctx.seq.clips.map((c) => [c.id, c]));
  const locked = new Set(ctx.seq.tracks.filter((t) => t.locked).map((t) => t.id));
  const pairOf = (id: string) => {
    const link = ui.get(id)?.linkId;
    return link === undefined ? [] : ctx.seq.clips.filter((c) => c.linkId === link);
  };
  const named = new Set(ops.map((o) => (deedOf(o) === undefined ? "" : `${deedOf(o)} ${(o as { id: string }).id}`)));
  const said = new Set(ops.flatMap((o) => (o.op === "link_clips" ? o.clips : [])));
  const first = new Map<Id, EngineOp>();
  const out = ops.map((o): EngineOp => {
    const deed = deedOf(o);
    if (deed === undefined) return o;
    const { id } = o as { id: string };
    const pair = pairOf(id);
    if (pair.length < 2) return o;
    const kept = ctx.clips.get(id)?.link !== undefined;
    // Deleting it needs no link, and a locked clip can't be given one.
    const put = !kept && o.op !== "remove_clip" && !said.has(id) && !pair.some((c) => locked.has(c.trackId));
    if (put) first.set(ui.get(id)!.linkId!, { op: "link_clips", clips: pair.map((c) => c.id) });
    const left = pair.some((c) => !named.has(`${deed} ${c.id}`) && (o.op !== "split_clip" || (o.frame > c.start && o.frame < c.start + c.duration)));
    return (kept || put) && left ? ({ ...o, alone: true } as EngineOp) : o;
  });
  return [...first.values(), ...out];
}

/** The most the engine takes in the fraction of a speed. */
const PARTS = 1_000_000n;

/** How fast it goes from its start to its end; of one that changes its speed between them there is no such number. */
function evenSpeed(c: EngineClip): Rational {
  const first = parseTime(c.speed ?? 1);
  const less = (a: Rational, b: Rational) => sub(a, b).n < 0n;
  const [none, long] = [rational(0n), parseTime(c.duration)];
  const ramps = (c.ramps ?? []).map((r, i, all) => ({ at: parseTime(r.at), until: add(parseTime(r.at), parseTime(r.duration)), before: i ? parseTime(all[i - 1]!.to) : first, to: parseTime(r.to) }));
  if (ramps.some((r) => less(r.at, long) && less(none, r.until))) throw invalid(VARIES);
  // Every ramp is behind its start or past its end.
  return ramps.filter((r) => !less(none, r.until)).at(-1)?.to ?? first;
}

/** The speed at which `c` lasts so many frames: exactly as filmed when that is as long as what it plays, and the one it has when it only turns round. */
function speedFor(c: EngineClip, now: Rational, frames: number, turns: boolean, fps: Rational): Rational {
  const pace = now.n < 0n ? { n: -now.n, d: now.d } : now;
  if (turns && spanFrames(parseTime(c.start), parseTime(c.duration), fps).duration === frames) return pace;
  const plays = mul(parseTime(c.duration), pace);
  if (Math.round(toNumber(plays) * toNumber(fps)) === frames) return rational(1n);
  const lasts = frameTime(frames, fps);
  const speed = mul(plays, { n: lasts.d, d: lasts.n });
  if (speed.n <= PARTS && speed.d <= PARTS) return speed;
  // A sound's odd length can make a long fraction: the nearest with numbers as long as they may be.
  const exact = toNumber(speed);
  const d = Math.floor(Number(PARTS) / Math.max(1, exact));
  return rational(BigInt(Math.max(1, Math.round(exact * d))), BigInt(d));
}

/** A pair only this client worked out, put down as one first: the engine then keeps the two in step. */
function linkFirst(ctx: EditContext, id: Id): EngineOp[] {
  const link = ctx.seq.clips.find((c) => c.id === id)?.linkId;
  const pair = link === undefined || ctx.clips.get(id)?.link !== undefined ? [] : ctx.seq.clips.filter((c) => c.linkId === link);
  return pair.length > 1 ? [{ op: "link_clips", clips: pair.map((c) => c.id) }] : [];
}

function opsFor(op: EditOp, ctx: EditContext, plan: EditPlan): EngineOp[] {
  const taken = plan.taken;
  const reason = UNSUPPORTED_EDITS[op.type];
  if (reason) throw unsupported(reason);
  const at = (frames: number) => framesToTime(frames, ctx.fps);

  switch (op.type) {
    case "batch":
      // Picture first, so linked sound can take the `X-sound` id whatever the order.
      // A picture may target a row added in this same batch ("t-v2"): resolve it by that row's ref.
      for (const o of op.ops) {
        if (o.type !== "insert" || !o.clip.linkId) continue;
        const row = op.ops.find((a): a is Extract<EditOp, { type: "addTrack" }> => a.type === "addTrack" && a.track.id === o.clip.trackId);
        if (parseTrackId(plan.rows.get(o.clip.trackId) ?? row?.track.ref ?? o.clip.trackId)?.stream === "video") plan.pictureFor.set(o.clip.linkId, o.id);
      }
      {
        const all: EditPlan = { ...plan, moved: clipsMoved(op.ops, ctx) };
        const ops = op.ops.flatMap((o) => opsFor(o, ctx, all));
        // A group can go past the end first and come back: what hangs is said once, for all of the way.
        const groups = new Map<string, number>();
        for (const o of op.ops) if (o.type === "moveGroup") groups.set(o.path, (groups.get(o.path) ?? 0) + o.delta);
        ops.push(...[...groups].flatMap(([path, by]) => (by ? rehung(ctx, path, by, all.moved) : [])));
        // A picture put in with its sound: they belong together from the start.
        const added = new Set(ops.flatMap((o) => (o.op === "add_clip" ? [o.id] : [])));
        const pairs = !ctx.keepsLinks ? [] : op.ops.flatMap((o) => (o.type === "insert" && added.has(soundIdFor(o.id)) ? [{ op: "link_clips" as const, clips: [o.id, soundIdFor(o.id)] }] : []));
        return [...ops, ...pairs];
      }

    case "link":
      if (!ctx.keepsLinks) throw unsupported(LINKS);
      op.clipIds.forEach((id) => clipOf(ctx, id));
      return [{ op: "link_clips", clips: op.clipIds, ...(op.linked ? {} : { linked: false as const }) }];

    case "group":
      if (!ctx.groupsClips) throw unsupported(CLIP_GROUPS);
      op.clipIds?.forEach((id) => clipOf(ctx, id));
      return [{ op: "group_range", group: op.path, ...(op.clipIds?.length ? { clips: op.clipIds } : {}), ...(op.cueIds?.length ? { cues: op.cueIds } : {}), ...(op.layerIds?.length ? { layers: op.layerIds } : {}) }];
    case "renameGroup":
      if (!ctx.groupsClips) throw unsupported(CLIP_GROUPS);
      if (op.to === op.path) return [];
      return [
        // The engine takes no hidden group apart: what is in it would show at once. That is what is asked for here.
        ...(op.to === null && ctx.seq.layerGroups?.some((g) => g.path === op.path && g.hidden) ? [{ op: "set_group" as const, group: op.path, hidden: false }] : []),
        { op: "rename_group", group: op.path, to: op.to },
      ];
    case "moveGroup":
      if (!ctx.groupsClips) throw unsupported(CLIP_GROUPS);
      return op.delta === 0 ? [] : [{ op: "move_group", group: op.path, delta_frames: op.delta }, ...(plan.moved ? [] : rehung(ctx, op.path, op.delta))];
    case "groupState":
      return [{ op: "set_group", group: op.path, ...op.patch }];
    case "removeGroup":
      return [{ op: "remove_group", group: op.path }];

    case "speed": {
      if (!ctx.setsSpeed) throw unsupported(CLIP_SPEED);
      const c = clipOf(ctx, op.clipId);
      const now = evenSpeed(c);
      const pace = speedFor(c, now, op.duration, op.backwards !== now.n < 0n, ctx.fps);
      const speed = op.backwards ? { n: -pace.n, d: pace.d } : pace;
      if (eq(speed, now)) return [];
      const link = ctx.seq.clips.find((x) => x.id === c.id)?.linkId;
      const sound = c.stream === "audio" || (link !== undefined && ctx.seq.clips.some((x) => x.linkId === link && ctx.clips.get(x.id)?.stream === "audio"));
      return [...linkFirst(ctx, c.id), { op: "set_speed", clip: c.id, speed: formatTime(speed), ...(op.push ? { push: true as const } : {}), ...(sound ? { pitch: "follow" as const } : {}) }];
    }

    case "hold": {
      if (!ctx.setsSpeed) throw unsupported(CLIP_SPEED);
      const c = clipOf(ctx, op.clipId);
      return [...linkFirst(ctx, c.id), { op: "set_speed", clip: c.id, speed: "0", at: at(op.at), duration: at(op.duration), sound: "pause", push: true }];
    }

    case "insert": {
      const c = op.clip;
      if (!c.assetId) throw unsupported("Text clips aren’t wired to the engine yet.");
      const ref = trackRef(plan, c.trackId);
      if (!ref) throw invalid(`There’s no track ${c.trackId}.`);
      const m = ctx.media.get(c.assetId);
      if (!m) throw invalid("That media isn’t in this project.");
      if (ref.stream === "video" && !m.video) throw invalid(`${m.name} has no picture to put on ${c.trackId}.`);
      if (ref.stream === "audio" && !m.audio) throw invalid(`${m.name} has no sound to put on ${c.trackId}.`);
      // Linked sound inserted with its picture X is stored as `X-sound`.
      const picture = c.linkId && ref.stream === "audio" ? plan.pictureFor.get(c.linkId) : undefined;
      const id = picture ? soundIdFor(picture) : op.id;
      if (!ENGINE_ID.test(id) || (ref.stream === "video" && c.linkId && !ENGINE_ID.test(soundIdFor(id)))) {
        throw invalid(`Clip id ${JSON.stringify(op.id)} isn’t valid for the engine.`);
      }
      if (taken.has(id)) throw invalid(`There’s already a clip ${id}.`);
      taken.add(id);
      return [
        {
          op: "add_clip",
          id,
          media: m.hash,
          stream: ref.stream,
          track: ref.track,
          start: at(c.start),
          source_in: at(c.sourceIn),
          duration: at(c.duration),
        },
      ];
    }

    case "move": {
      const dest = new Map<string, TrackRef>();
      for (const [id, trackId] of Object.entries(op.tracks ?? {})) {
        const to = trackRef(plan, trackId);
        if (!to) throw invalid(`There’s no track ${trackId}.`);
        const c = clipOf(ctx, id);
        if (to.stream !== c.stream) throw invalid(`A ${c.stream} clip can’t go on ${trackId}.`);
        dest.set(id, to);
      }
      // The engine checks each move in order, so clips moving the same way
      // go front first: later ones never land on ones still to move.
      const order = op.clipIds.map((id) => clipOf(ctx, id)).sort((a, b) => {
        const d = sub(parseTime(a.start), parseTime(b.start)).n;
        const s = d < 0n ? -1 : d > 0n ? 1 : 0;
        return op.delta > 0 ? -s : s;
      });
      return order.flatMap((c): EngineOp[] => {
        const to = dest.get(c.id);
        const track = to && to.track !== c.track ? to.track : undefined;
        if (op.delta === 0 && track === undefined) return [];
        return [{ op: "move_clip", id: c.id, ...(op.delta !== 0 ? { delta_frames: op.delta } : {}), ...(track !== undefined ? { track } : {}) }];
      });
    }

    case "addTrack": {
      // Engine tracks are numbered and exist once a clip is on them, so a new row
      // is only remembered here for the ops that follow. Only the next row up
      // (pictures) or down (sound) can be added: the engine can't renumber tracks.
      const ref = parseTrackId(op.track.ref);
      if (!ref) throw invalid(`There’s no track ${op.track.ref}.`);
      const existing = ctx.seq.tracks.filter((t) => parseTrackId(t.id)?.stream === ref.stream).length;
      const added = [...plan.rows.values()].filter((r) => parseTrackId(r)?.stream === ref.stream).length;
      if (ref.track !== existing + added) throw unsupported("The engine can only add a track above the top picture track or below the last sound track.");
      plan.rows.set(op.track.id, op.track.ref);
      // A row that is as every new one needs nothing said.
      const role = op.track.role as AudioRole;
      const own = { ...(role !== "audio" && AUDIO_ROLES.includes(role) ? { role } : {}), ...(op.track.muted ? { muted: true } : {}) };
      return ref.stream === "audio" && Object.keys(own).length ? [{ op: "set_track", track: ref.track, ...own }] : [];
    }

    case "trim":
      clipOf(ctx, op.clipId);
      return op.delta === 0 ? [] : [{ op: "trim_clip", id: op.clipId, edge: op.edge, delta_frames: op.delta }];

    case "delete": {
      // A scene whose last clip goes, goes with it: nothing in the app would show it any more. Undo brings back both.
      const gone = new Set(op.clipIds);
      const shows = (goes: boolean) => new Set([...ctx.clips.values()].filter((c) => gone.has(c.id) === goes).flatMap((c) => sceneIn(c.media) ?? []));
      const still = shows(false);
      return [...op.clipIds.map((id) => ({ op: "remove_clip" as const, id: clipOf(ctx, id).id })), ...[...shows(true)].filter((id) => !still.has(id)).map((id) => ({ op: "remove_sequence" as const, id }))];
    }

    case "nameScene":
      return [{ op: "set_sequence", id: op.id, name: op.name }];
    case "addScene": {
      const track = Math.min(...ctx.seq.tracks.map((t) => parseTrackId(t.id)).flatMap((r) => (r?.stream === "video" ? [r.track] : [])));
      return [
        ...(roomAt(ctx.seq, op.at).goes.size ? [{ op: "shift_from" as const, at: at(op.at), by: at(op.duration) }] : []),
        { op: "set_sequence", id: op.id, name: op.name },
        { op: "add_clip", id: op.clipId, media: sceneAsset(op.id), stream: "video", track: Number.isFinite(track) ? track : 0, start: at(op.at), source_in: "0", duration: at(op.duration) },
      ];
    }
    case "fitScene": {
      const { by, pair, end, moves } = fitOf(ctx.seq, op.clipId);
      if (!by) return [];
      // Linked, they are trimmed as one.
      const trim = pair.slice(0, 1).map((id) => ({ op: "trim_clip" as const, id, edge: "end" as const, delta_frames: by }));
      const shift = moves ? [{ op: "shift_from" as const, at: at(end), by: framesToTime(by, ctx.fps) }] : [];
      // Room is made before it is needed, and closed once it is free.
      return by > 0 ? [...shift, ...trim] : [...trim, ...shift];
    }
    case "makeScene": {
      // By name, a group too: what is linked with something in it goes along, as was looked at beforehand.
      const { clips, layers, cues } = chosenFor(ctx.seq, op.clipIds, op.group);
      const ids = (all: readonly { id: Id }[]) => all.map((o) => o.id);
      return [{ op: "set_sequence", id: op.id, name: op.name, clip: op.clipId, ...(clips.length ? { clips: ids(clips) } : {}), ...(layers.length ? { layers: ids(layers) } : {}), ...(cues.length ? { cues: ids(cues) } : {}) }];
    }
    case "apartScene": {
      const id = sceneIn(clipOf(ctx, op.clipId).media);
      if (id === undefined) throw invalid("That is no scene.");
      return [{ op: "remove_sequence", id, apart: true }];
    }
    case "importScenes": {
      const { format, ...rest } = op;
      // Its times are counted in the frames it has then.
      if (format) return [...opsFor({ type: "settings", patch: format }, ctx, plan), ...opsFor(rest, { ...ctx, fps: parseTime(format.rate) }, plan)];
      // Room for all of them once, then each in its place, as an empty scene goes in.
      return opsFor({ type: "addScene", id: "", clipId: "", name: "", at: op.at, duration: op.scenes.reduce((sum, s) => sum + s.duration, 0) }, ctx, plan).flatMap((o): EngineOp[] =>
        o.op === "shift_from" ? [o] : o.op !== "add_clip" ? [] : placesOf(op).flatMap((s): EngineOp[] => [
          { op: "set_sequence", id: s.id, name: s.name, file: s.file },
          { ...o, id: s.clipId, media: sceneAsset(s.id), start: at(s.start), duration: at(s.duration), ...(s.sound ? { sound: true } : {}) },
          ...(s.sound && s.gainDb ? [{ op: "set_clip_gain" as const, clip: soundIdFor(s.clipId), gain_db: s.gainDb }] : []),
        ]),
      );
    }
    case "sceneSound": {
      const c = clipOf(ctx, op.clipId);
      const id = soundIdFor(c.id);
      return [
        { op: "add_clip", id, media: c.media, stream: "audio", track: op.track, start: c.start, source_in: c.source_in, duration: c.duration },
        { op: "link_clips", clips: [c.id, id] },
      ];
    }

    case "split": {
      // One split_clip per clip (contract 0.11.0): the engine keeps fades and
      // level changes on their side of the cut and refuses a cut it can't make.
      const ops: EngineOp[] = [];
      // A linked pair splits together, so neither half loses its link; but not a partner on a locked track: that one is
      // left as it is, as the app says (splitPlan), and the engine is told so (forPairs).
      const locked = new Set(ctx.seq.tracks.filter((t) => t.locked).map((t) => t.id));
      const ids = new Set(op.clipIds);
      for (const id of op.clipIds) {
        const link = ctx.seq.clips.find((c) => c.id === id)?.linkId;
        if (link) for (const c of ctx.seq.clips) if (c.linkId === link && !locked.has(c.trackId)) ids.add(c.id);
      }
      const targets = [...ids]
        .map((id) => ({ ui: ctx.seq.clips.find((c) => c.id === id), c: clipOf(ctx, id) }))
        .filter(({ ui }) => ui && op.at > ui.start && op.at < ui.start + ui.duration)
        .map(({ c }) => c)
        // Pictures first, so a split pair's right halves stay a pair (Y, Y-sound).
        .sort((a, b) => (a.stream === b.stream ? 0 : a.stream === "video" ? -1 : 1));
      const rightOf = new Map<string, string>();
      for (const c of targets) {
        const partner = c.stream === "audio" && c.id.endsWith(SOUND_SUFFIX) ? rightOf.get(c.id.slice(0, -SOUND_SUFFIX.length)) : undefined;
        let newId: string;
        if (partner && !taken.has(soundIdFor(partner))) {
          newId = soundIdFor(partner);
          taken.add(newId);
        } else {
          newId = freshId(`${c.id.endsWith(SOUND_SUFFIX) ? c.id.slice(0, -SOUND_SUFFIX.length) : c.id}-${op.at}`, taken, c.stream === "video");
        }
        rightOf.set(c.id, newId);
        ops.push({ op: "split_clip", id: c.id, frame: op.at, new_id: newId });
      }
      return ops;
    }

    case "track": {
      const ref = parseTrackId(op.trackId);
      const current = ctx.seq.tracks.find((t) => t.id === op.trackId);
      if (!ref || !current) throw invalid(`There’s no track ${op.trackId}.`);
      const out: { muted?: boolean; solo?: boolean; role?: AudioRole; gain_db?: number; hidden?: boolean; locked?: boolean } = {};
      for (const [key, value] of Object.entries(op.patch) as [keyof typeof op.patch, unknown][]) {
        if (key === "soloed" && value === false && ctx.storedSolo?.has(op.trackId)) {
          // A solo stored in the engine (shown as stale, never applied): turning it off clears it there, as one
          // undoable edit, and drops any held solo so an undo shows the engine's again. Never written on open.
          out.solo = false;
          plan.local.set(op.trackId, { ...plan.local.get(op.trackId), soloed: undefined });
        } else if (value === current[key]) {
          continue; // already so; nothing to ask for
        } else if (key === "soloed" && value === false) {
          plan.local.set(op.trackId, { ...plan.local.get(op.trackId), soloed: undefined });
        } else if (ctx.keepsState && (key === "locked" || (key === "hidden" && ref.stream === "video")) && typeof value === "boolean") {
          out[key] = value;
        } else if (key === "hidden" || key === "locked" || key === "color" || key === "soloed") {
          // Held by this client for the session; the engine doesn't store them. Solo is monitoring only: it never
          // reaches the engine, so it never changes an export.
          const local = plan.local.get(op.trackId) ?? {};
          plan.local.set(op.trackId, { ...local, [key]: value } as LocalTrack);
        } else if (ref.stream === "audio" && key === "muted" && typeof value === "boolean") out.muted = value;
        else if (ref.stream === "audio" && key === "role" && AUDIO_ROLES.includes(value as AudioRole)) out.role = value as AudioRole;
        else if (ref.stream === "audio" && key === "gainDb" && typeof value === "number") {
          if ((current.gainDb ?? 0) !== value) out.gain_db = value;
        }
        else throw unsupported(ref.stream === "video" ? "Picture tracks have no mute, solo or role in the engine yet." : "The engine doesn’t support that track setting.");
      }
      if (!Object.keys(out).length) return [];
      return [ref.stream === "video" ? { op: "set_track", stream: "video", track: ref.track, ...out } : { op: "set_track", track: ref.track, ...out }];
    }

    case "master":
      return (ctx.seq.masterGainDb ?? 0) === op.gainDb ? [] : [{ op: "set_master_gain", gain_db: op.gainDb }];

    case "clipGain": {
      const c = ctx.clips.get(op.clipId);
      if (!c || c.stream !== "audio") throw invalid("Only a sound clip has a volume.");
      return (c.gain_db ?? 0) === op.gainDb ? [] : [{ op: "set_clip_gain", clip: op.clipId, gain_db: op.gainDb }];
    }

    case "levelChange": {
      const c = ctx.clips.get(op.clipId);
      if (!c || c.stream !== "audio") throw invalid("Only a sound clip has a volume.");
      const g = op.change;
      // An untouched time goes back exactly as the engine holds it ("1/3", not "333/1000"): a rounded edge would
      // move it off the frame, and a split there would land inside the change.
      const was = c.gains?.find((x) => x.id === g.id);
      const keep = (t: Time | undefined, s: number) => (t !== undefined && seconds(t) === s ? t : secondsTime(s));
      return [{ op: "set_gain", clip: op.clipId, id: g.id, offset: keep(was?.offset, g.offset), duration: keep(was?.duration, g.duration), gain_db: g.gainDb, ramp: keep(was?.ramp, g.ramp) }];
    }

    case "moveTrack": {
      const from = trackRef(plan, op.trackId);
      const to = trackRef(plan, op.to);
      if (!from || !to || from.stream !== to.stream) throw invalid("A track moves only among tracks of its kind.");
      return from.track === to.track ? [] : [{ op: "move_track", stream: from.stream, from: from.track, to: to.track }];
    }

    case "removeTrack": {
      // Only the edge rows: removing their clips removes the row, and no other track is renumbered.
      // Linked partners elsewhere keep their clips (forPairs), and have nothing to be linked to any more.
      const why = removeTrackUnsupported(ctx.seq, op.trackId);
      if (why) throw unsupported(why);
      const ref = trackRef(plan, op.trackId)!;
      // The row goes: so do its held settings, or a row re-added with the same id would inherit them.
      plan.local.set(op.trackId, { hidden: undefined, locked: undefined, soloed: undefined, color: undefined });
      // A stored solo would stay on the engine's row and come back on sound put there later.
      const clear: EngineOp[] = ctx.storedSolo?.has(op.trackId) ? [{ op: "set_track", track: ref.track, solo: false }] : [];
      // So would a stored hide.
      if (ctx.keepsState && ref.stream === "video" && ctx.seq.tracks.some((t) => t.id === op.trackId && t.hidden)) clear.push({ op: "set_track", stream: "video", track: ref.track, hidden: false });
      return [...clear, ...[...ctx.clips.values()]
        .filter((c) => c.stream === ref.stream && c.track === ref.track)
        .map((c) => ({ op: "remove_clip" as const, id: c.id }))];
    }

    case "settings": {
      // Only what changes: the engine refuses an op that changes nothing. One edit_apply, one undo.
      const p = op.patch;
      const s = ctx.seq;
      const out: EngineOp[] = [];
      if (p.title !== undefined && (p.title ?? undefined) !== s.title) out.push(p.title === null ? { op: "set_project_name" } : { op: "set_project_name", name: p.title });
      const width = p.width ?? s.frame.width;
      const height = p.height ?? s.frame.height;
      if (width !== s.frame.width || height !== s.frame.height) out.push({ op: "set_canvas", width, height });
      const rate = p.rate !== undefined && p.rate !== (s.rate ?? String(s.fps)) ? p.rate : undefined;
      const audio = p.audioRate !== undefined && p.audioRate !== (s.audioRate ?? 48000) ? p.audioRate : undefined;
      if (rate !== undefined || audio !== undefined) out.push({ op: "set_timeline_rates", ...(rate !== undefined ? { frame_rate: rate } : {}), ...(audio !== undefined ? { audio_rate: audio } : {}) });
      if (p.target !== undefined && (p.target ?? undefined) !== s.target) out.push(p.target === null ? { op: "set_target_duration" } : { op: "set_target_duration", duration: secondsTime(p.target) });
      return out;
    }

    case "addEffect":
    case "updateEffect":
    case "removeEffect":
    {
      // Bypass is counted in the cap, so it plays no part here.
      const why = effectProblem((clipOf(ctx, op.clipId).effects ?? []).map((e) => ({ id: e.id, effect: e.effect, radius: e.radius ?? 0 })), op);
      if (why) throw invalid(why);
      return [effectOp(op)];
    }

    case "addTransition":
    case "updateTransition":
    case "removeTransition":
      return [transitionOp(op, ctx.fps)];

    case "value":
      return valueOps(op, ctx);

    case "keyframe": {
      const lane = laneOf(op.target);
      if (op.remove) return [{ op: "remove_keyframe", clip: op.clipId, ...lane, at: keyTime(ctx, op.clipId, op.target, op.at) }];
      if (!op.set) return [];
      const { value } = op.set;
      const clip = ctx.seq.clips.find((c) => c.id === op.clipId);
      const keys = clip ? keyframesOf(clip, op.target) : [];
      // The engine keeps the ease of a key that is there, and takes a new one without for linear.
      const stands = keys.some((k) => k.at === op.at) ? "linear" : easeOfNew(keys, op.at);
      const ease = op.set.ease ?? (stands === "linear" ? undefined : stands);
      return [{ op: "set_keyframe", clip: op.clipId, ...lane, at: keyTime(ctx, op.clipId, op.target, op.at), value: toEngineValue(op.target, value), ...(ease ? { ease } : {}) }];
    }

    case "moveKeyframe":
      return [{ op: "move_keyframe", clip: op.clipId, ...laneOf(op.target), from: keyTime(ctx, op.clipId, op.target, op.from), to: at(op.to) }];

    case "clearKeyframes":
      return [{ op: "clear_keyframes", clip: op.clipId, ...laneOf(op.target) }];

    case "reset":
      return resetOps(op, ctx);

    case "setCaptions":
      return [{ op: "set_captions", captions: op.captions && captionsToEngine(op.captions, ctx) }];

    case "cueText":
      return [{ op: "update_cue", id: op.cueId, text: op.text }];

    case "cueTime": {
      const own = op.by === undefined ? undefined : ctx.cues?.find((q) => q.id === op.cueId);
      // Moved as it is, to the thousandth: those from speech touch, and beside others that move exactly a rounded one would land on them.
      if (own) return [{ op: "update_cue", id: op.cueId, ...moved(own, op.by!, ctx.fps) }];
      return [{ op: "update_cue", id: op.cueId, ...(op.start !== undefined ? { start: at(op.start) } : {}), ...(op.end !== undefined ? { end: at(op.end) } : {}) }];
    }

    case "removeCue":
      return [{ op: "remove_cue", id: op.cueId }];

    case "captionStyle": {
      const cue = op.cueId ? { cue: op.cueId } : {};
      if (!op.patch) return [{ op: "set_caption_style", ...cue, reset: true }];
      const fields: EngineCaptionStylePatch = styleToEngine(op.patch, ctx);
      // DM Sans is the engine's default, reached by clearing the font (null, 0.36.1): a cue's then follows the
      // track's, a track's goes back to DM Sans. Already clear, there is nothing to send (the engine refuses an op
      // that changes nothing).
      if (op.patch.font === BUNDLED_FONT) {
        const track = ctx.seq.captions;
        const trackFont = track?.style.font ?? BUNDLED_FONT;
        // On a cue, clearing shows the track's font, so DM Sans can't be had there while the track has another.
        if (op.cueId && trackFont !== BUNDLED_FONT) throw unsupported(CAPTION_FONT_CUE);
        const own = op.cueId ? (track?.cues.find((c) => c.id === op.cueId)?.style?.font ?? BUNDLED_FONT) : trackFont;
        if (own !== BUNDLED_FONT) fields.font = null;
      }
      // As every track begins: cleared, so that the state says nothing of it. The history keeps what was set before: an
      // older Tomada doesn't open the project again for it.
      if (!op.cueId) for (const [app, engine] of LOOK) if (op.patch[app] === DEFAULT_CAPTION_STYLE[app]) fields[engine] = null;
      if (!op.cueId && op.patch.look === "none") fields.look = null;
      return Object.keys(fields).length ? [{ op: "set_caption_style", ...cue, ...fields }] : [];
    }

    case "captionTrack":
      return [{ op: "set_caption_track", ...op.patch }];

    case "layers": {
      const whole = layersOnly(ctx.seq, op.group);
      if (whole !== undefined && op.act.do === "letGo") return [{ op: "set_group", group: whole, follow: null }];
      const change = whole === undefined ? null : groupChange(ctx.seq, whole, op.act);
      if (change === "nothing") return [];
      if (change) {
        const group = whole!;
        if ("by" in change) return [{ op: "move_group", group, delta_frames: change.by }, ...rehung(ctx, group, change.by, plan.moved)];
        if ("edge" in change) return [{ op: "trim_group", group, edge: change.edge, to: framesToTime(change.to, ctx.fps) }, ...(change.edge === "start" ? rehungTrim(ctx, group, change.to) : [])];
        return [{ op: "move_group", group, dx: change.dx, dy: change.dy }];
      }
      const raw = rawLayers(ctx);
      // Moved in one edit with the clip that says its word: the moment comes along by itself.
      const along = op.act.do === "shift" && plan.moved ? goesAlong(ctx, op.act.by, plan.moved) : undefined;
      return changesIn(ctx.seq, op.ids, op.act, whole).flatMap((c) => layerOps(c, raw.get(c.id), ctx.fps, along));
    }
    case "removeLayers":
      if (layersOnly(ctx.seq, op.group) !== undefined) return [{ op: "remove_group", group: op.group! }];
      return op.ids.map((id) => ({ op: "remove_layer" as const, id }));

    case "moveMoments":
      // Looked at again: an agent may have changed it while it was in the hand, and set_moment replaces what it follows, or makes one anew.
      for (const id of op.ids) {
        const m = ctx.seq.moments?.find((x) => x.id === id);
        if (!m) throw invalid(`“${id}” isn’t in the project any more.`);
        if (m.follows) throw invalid(`“${id}” follows ${m.follows} now, so it stays there.`);
      }
      return op.ids.map((id) => ({ op: "set_moment" as const, id, at: at(op.at) }));

    case "layerState": {
      if (!ctx.keepsState) throw unsupported(LAYER_STATE);
      // Shown or unlocked by itself it would still be hidden or locked with its group: that would seem to do nothing.
      const targets = layerTargets(ctx.seq, op);
      for (const l of (ctx.seq.layers ?? []).filter((l) => targets.ids.includes(l.id)))
        for (const k of ["hidden", "locked"] as const) {
          const held = l.held?.[k];
          if (op.patch[k] === false && held && !held.own) throw unsupported(`It’s ${k} with the group ${groupName(held.by)}. ${k === "hidden" ? "Show" : "Unlock"} the group instead.`);
        }
      // What is so already is left out: the engine refuses an edit that changes nothing.
      const { onGroups, onLayers } = flagged(ctx.seq.layers ?? [], ctx.seq.layerGroups ?? [], targets, op.patch);
      // From the outermost group in: what is in a locked one can't be unlocked before it is.
      const groups = [...onGroups].sort(([a], [b]) => a.length - b.length).map(([group, patch]): EngineOp => ({ op: "set_group", group, ...patch }));
      return [...groups, ...[...onLayers].map(([layer, patch]): EngineOp => ({ op: "set_layer", layer, ...patch }))];
    }
    case "props":
    case "frame":
      throw unsupported(reason ?? "Not supported by the engine.");
  }
}

/** How far this edit moves each clip in all, by its id. */
function clipsMoved(ops: readonly EditOp[], ctx: EditContext): Map<Id, number> {
  const net = new Map<Id, number>();
  const add = (id: Id, by: number) => net.set(id, (net.get(id) ?? 0) + by);
  for (const o of ops) {
    if (o.type === "move") o.clipIds.forEach((id) => add(id, o.delta));
    if (o.type === "moveGroup") for (const c of ctx.seq.clips) if (within(c.group, o.path)) add(c.id, o.delta);
  }
  return net;
}

/** Whether a moment moves by as much as what hangs on it, `by` frames: with its clip, or taken along by the engine with a whole group. */
function goesAlong(ctx: EditContext, by: number, moved: ReadonlyMap<Id, number> | undefined, group?: string): (moment: string) => boolean {
  const { layers = [], layerGroups = [], clips, moments = [] } = ctx.seq;
  const inside = (path: string | undefined) => group !== undefined && within(path, group);
  // The engine takes one that follows nothing along when all that hangs on it moves with one group.
  const elsewhere = new Set([
    ...layers.filter((l) => !inside(l.group)).flatMap(momentsOn),
    ...[...clips.filter((c) => !inside(c.group)), ...layerGroups.filter((g) => !inside(g.path))].flatMap((x) => (x.tied ?? []).map((t) => t.moment)),
  ]);
  return (id) => {
    const m = moments.find((m) => m.id === id);
    if (!m) return false;
    if (m.lost || !m.follows) return group !== undefined && !elsewhere.has(id);
    return m.clip !== undefined && (moved?.get(m.clip) === by || (!moved && inside(clips.find((c) => c.id === m.clip)?.group)));
  };
}

const rawLayers = (ctx: EditContext) => new Map((Array.isArray(ctx.state?.layers) ? (ctx.state.layers as RawLayer[]) : []).map((l) => [l.id, l]));

/** After a group has moved in time: what hangs on a moment that stays is said again at its new distance, else the engine puts it back. */
function rehung(ctx: EditContext, group: string, by: number, moved?: ReadonlyMap<Id, number>): EngineOp[] {
  const along = goesAlong(ctx, by, moved, group);
  const raw = rawLayers(ctx);
  const layers = (ctx.seq.layers ?? []).filter((l) => within(l.group, group) && momentsOn(l).some((m) => !along(m))).flatMap((l) => {
    const own = raw.get(l.id);
    // Its times have moved with the group already: said again only where that sets the distance.
    return layerOps({ id: l.id, patch: { shift: by } }, own, ctx.fps, along).filter((op) => op.op !== "set_layer" || [own?.start_on, own?.end_on].some((tie) => tie && !along(tie.moment)));
  });
  const step = frameTime(by, ctx.fps);
  const later = (t: Time) => formatTime(add(parseTime(t), step));
  const groups = ((ctx.state?.layer_groups as EngineLayerGroup[] | undefined) ?? []).filter((g) => within(g.group, group)).flatMap((g): EngineOp[] => {
    const lanes = (g.keyframes ?? []).filter((l) => l.keys.some((k) => k.on && !along(k.on.moment)));
    if (!lanes.length) return [];
    const keys = (l: (typeof lanes)[number]) => l.keys.map((k) => ({ ...k, at: later(k.at), ...(k.on && !along(k.on.moment) ? { on: { moment: k.on.moment, offset: later(k.on.offset ?? "0") } } : {}) }));
    return [{ op: "set_group", group: g.group, keyframes: lanes.map((l) => ({ property: l.property, keys: keys(l) })) }];
  });
  return [...layers, ...groups];
}

/** After a group's start was trimmed: the engine keeps each layer's start where it was put, but not its keys. */
function rehungTrim(ctx: EditContext, group: string, to: number): EngineOp[] {
  const inside = (ctx.seq.layers ?? []).filter((l) => within(l.group, group));
  const from = Math.min(...inside.map((l) => l.start));
  const raw = rawLayers(ctx);
  return inside
    .filter((l) => l.tied && (l.start < to || (to < from && l.start === from)))
    .flatMap((l) => layerOps({ id: l.id, patch: { start: to } }, raw.get(l.id), ctx.fps).filter((op) => op.op === "set_keyframes"));
}

/** An unused engine id from `base`; for a picture, its `-sound` partner id must be free too. */
function freshId(base: string, taken: Set<string>, picture: boolean): string {
  const clean = base.replace(/[^A-Za-z0-9_-]/g, "_").slice(0, 48);
  const free = (id: string) => !taken.has(id) && (!picture || !taken.has(soundIdFor(id)));
  let id = clean;
  for (let n = 2; !free(id); n++) id = `${clean}-${n}`;
  taken.add(id);
  return id;
}

/**
 * What a move_track renumbers, old track id -> new: `from` goes to `to`, and the tracks between shift one place back
 * toward `from`. Empty tracks included, so held settings (hidden, lock, colour) go with their track exactly.
 */
export function movePermutation(stream: "video" | "audio", from: number, to: number): Map<Id, Id> {
  const moves = new Map<Id, Id>();
  if (from === to) return moves;
  const step = from < to ? -1 : 1;
  moves.set(trackId(stream, from), trackId(stream, to));
  for (let k = to; k !== from; k += step) moves.set(trackId(stream, k), trackId(stream, k + step));
  return moves;
}

/** Where each track ends up after all the track moves among `ops`, one after another; undefined when there are none. */
export function trackMovesIn(ops: readonly EngineOp[]): Map<Id, Id> | undefined {
  let all: Map<Id, Id> | undefined;
  for (const o of ops) {
    if (o.op !== "move_track") continue;
    const next = movePermutation(o.stream, o.from, o.to);
    const so: Map<Id, Id> = all ?? new Map();
    all = new Map([...new Set([...so.keys(), ...next.keys()])].map((id) => [id, next.get(so.get(id) ?? id) ?? so.get(id) ?? id]));
  }
  return all;
}

/**
 * A best guess at tracks that swapped places between two timelines with the same clips, for moves this client
 * didn't make (an agent's): old track id -> new, when every clip on each moved track went to one track and the moved
 * tracks only traded places among themselves. Empty otherwise, or when nothing moved.
 * ponytail: an empty track in the move can't be seen in the clips, so then nothing is followed; this client's own
 * moves, their undo and redo, use movePermutation instead.
 */
export function trackMoves(before: EngineClip[], after: EngineClip[]): Map<Id, Id> {
  const was = new Map(before.map((c) => [c.id, trackId(c.stream, c.track)]));
  if (was.size !== after.length) return new Map();
  const moves = new Map<Id, Id>();
  for (const c of after) {
    const from = was.get(c.id);
    const to = trackId(c.stream, c.track);
    if (from === undefined || (moves.has(from) && moves.get(from) !== to)) return new Map();
    moves.set(from, to);
  }
  for (const [from, to] of [...moves]) if (from === to) moves.delete(from);
  const targets = new Set(moves.values());
  if (targets.size !== moves.size || [...targets].some((t) => !moves.has(t))) return new Map();
  return moves;
}
