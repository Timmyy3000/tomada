import { add, frameAt, parseTime, sub, type Rational } from "../../adapter/engine/time";
import { hash } from "../../domain/hash";
import { within } from "../../domain/layers";
import { MAX_LAYERS } from "./playback";

/*
 * What the viewer can't draw itself, and which parts of the picture an edit changed, read from the project's state as
 * the engine reports it. Nothing here names what the engine can do: it lists what this viewer can draw, and anything
 * else (a new kind of layer, field or effect) goes to the engine.
 */

type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);
const list = (v: unknown): Json[] => (Array.isArray(v) ? v.filter(isObj) : []);
const only = (o: unknown, keys: string[]) => isObj(o) && Object.keys(o).every((k) => keys.includes(k));
/** Absent, or nothing in it. */
const none = (v: unknown) => v === undefined || v === null || (Array.isArray(v) && v.length === 0);

/** One frame range, [from, to). */
export interface Span {
  from: number;
  to: number;
}
const ALWAYS: Span = { from: -Infinity, to: Infinity };

export interface PicturePlan {
  /** Whether [from, to) has anything only the engine can draw. */
  engineOnly(from: number, to: number): boolean;
  /** Names the picture of [from, to): the same while nothing that can show there changes. */
  key(from: number, to: number): string;
}

const EASES = ["linear", "ease_in", "ease_out", "smooth", "back", "spring", "hold", "jump"];
const drawsEase = (e: unknown) => EASES.includes(e as string) || only(e, ["cubic_bezier"]);
const LANES = ["position", "scale", "rotation", "opacity", "effect"];

/** Whether the viewer draws this video clip as the engine does (Viewer's layerStyle and blurFilter). */
function drawsClip(c: Json): boolean {
  return (
    only(c, ["id", "media", "stream", "track", "start", "source_in", "duration", "transform", "framing", "effects", "keyframes", "still"]) &&
    (none(c.transform) || only(c.transform, ["x", "y", "scale", "rotation", "opacity"])) &&
    (none(c.framing) || ["fit", "fill", "stretch"].includes(c.framing as string)) &&
    (none(c.effects) || (Array.isArray(c.effects) && c.effects.every((e) => only(e, ["id", "effect", "radius", "bypass"]) && e.effect === "blur"))) &&
    (none(c.keyframes) ||
      (Array.isArray(c.keyframes) &&
        c.keyframes.every(
          (l) => only(l, ["property", "effect", "param", "keys"]) && LANES.includes(l.property) && (l.param === undefined || l.param === "radius") && Array.isArray(l.keys) && l.keys.every((k: unknown) => only(k, ["at", "value", "ease", "on"]) && drawsEase((k as Json).ease)),
        )))
  );
}
const drawsTransition = (t: Json) => only(t, ["id", "transition", "from", "to", "before", "after"]) && t.transition === "dissolve";

/** The parts of a timeline that are sound or bookkeeping: they never change the picture. */
const NOT_PICTURE = ["clips", "transitions", "captions", "audio_rate", "audio_tracks", "master_gain_db", "target_duration"];

/** Shows nowhere; only what names it takes it in. */
const NEVER: Span = { from: Infinity, to: -Infinity };

interface Item extends Span {
  json: string;
  /** Other items it names (a transition's clips, a mask's layer): their picture is part of its own. */
  refs: Item[];
}

/**
 * `state`: project_status's state, as the engine sent it. `fps`: the timeline's exact rate. `plays`: whether this
 * computer can decode a media file's picture; the engine reads formats the web view doesn't. `clear`: whether some of
 * it is transparent. The engine then mixes both sides of a dissolve, and the viewer only lays one over the other.
 */
export function planOf(state: Json, fps: Rational, plays: (media: string) => boolean = () => true, clear: (media: string) => boolean = () => false): PicturePlan {
  const timeline = isObj(state.timeline) ? state.timeline : {};
  const spans: Span[] = [];
  const items: Item[] = [];
  const byId = new Map<string, Item>();
  const loose: { item: Item; draws: boolean }[] = [];
  /** Items the viewer can't draw, or not here. */
  const engines = new Set<Item>();

  /** On screen for its own start and duration (or end), or its motion's: without an end, to the last frame. Absent or unreadable: null. */
  const timed = (o: Json): Span | null => {
    for (const t of [o, o.motion]) {
      if (!isObj(t) || (none(t.start) && none(t.duration) && none(t.end))) continue;
      try {
        const start = parseTime((t.start ?? 0) as string);
        const end = !none(t.duration) ? add(start, parseTime(t.duration as string)) : none(t.end) ? null : parseTime(t.end as string);
        return { from: frameAt(start, fps), to: end ? frameAt(end, fps) : Infinity };
      } catch {
        return null;
      }
    }
    return null;
  };
  /** A lock changes no picture, and "not hidden" is as if nothing were said. */
  const put = ({ locked: _locked, hidden, ...shown }: Json, draws: boolean, over?: Span) => {
    const o = hidden ? { ...shown, hidden } : shown;
    const span = over ?? timed(o);
    const item: Item = { ...(span ?? ALWAYS), json: JSON.stringify(o), refs: [] };
    items.push(item);
    if (typeof o.id === "string") byId.set(o.id, item);
    if (!draws) engines.add(item);
    if (!span) loose.push({ item, draws });
    else if (!draws) spans.push(span);
  };

  // A track's hide leaves its clips out of the picture, and its lock changes none. Anything else said of one is new.
  const tracks = list(timeline.video_tracks);
  const tracksKnown = tracks.every((t) => only(t, ["track", "hidden", "locked"]));
  const hiddenTracks = new Set(tracks.filter((t) => t.hidden).map((t) => t.track));
  const video = list(timeline.clips).filter((c) => c.stream !== "audio");
  const hiddenGroups = list(state.layer_groups).filter((g) => g.hidden).map((g) => String(g.group));
  /** Not in the picture: by its track, or with a group it is in. */
  const away = (c: Json) => hiddenTracks.has(c.track) || (typeof c.group === "string" && hiddenGroups.some((g) => within(c.group as string, g)));
  const clips = video.filter((c) => !away(c));
  const hiddenClips = new Set(video.filter(away).map((c) => c.id));
  // What is set on the groups around a thing changes its picture. What the groups are called, and a lock, change none.
  const groups = list(state.layer_groups);
  const setOn = (group: unknown) => {
    const its = typeof group === "string" ? groups.filter((g) => within(group, String(g.group))) : [];
    return { its, set: its.map(({ group: _path, hidden: _hidden, locked: _locked, ...g }) => g).filter((g) => Object.keys(g).length) };
  };
  // Which clips belong together changes no picture by itself. The keys, effects and blur of a group do since 0.54.0: they are the engine's to draw.
  for (const { link: _link, group, ...c } of clips) {
    const { set } = setOn(group);
    put(set.length ? { ...c, groups: set } : c, !set.length && drawsClip(c) && plays(String(c.media)));
  }
  for (const { group, ...l } of list(state.layers)) {
    const { its, set } = setOn(group);
    const hidden = !!l.hidden || its.some((g) => g.hidden);
    put({ ...l, ...(hidden ? { hidden } : {}), ...(set.length ? { groups: set } : {}) }, hidden, hidden ? NEVER : undefined);
  }
  const captions = isObj(timeline.captions) ? timeline.captions : null;
  // Captions fade with their group and take nothing else from it. One that does is the engine's to draw.
  for (const { group, ...c } of list(captions?.cues)) {
    if (away({ group })) continue;
    const fades = setOn(group).set.flatMap((g) => list(g.keyframes).filter((l) => l.property === "opacity"));
    put(fades.length ? { ...c, fades } : c, !fades.length);
  }
  const transitions = list(timeline.transitions).filter((t) => !hiddenClips.has(t.from) && !hiddenClips.has(t.to));
  const dissolves = transitions.filter(drawsTransition);
  for (const t of transitions) if (!dissolves.includes(t)) put(t, false);
  // A dissolve runs both its clips past the cut, where they have no span of their own: the viewer draws it only when it
  // draws both.
  for (const t of dissolves) {
    const [from, to] = [byId.get(t.from as string), byId.get(t.to as string)];
    const cut = clips.find((c) => c.id === t.to)?.start;
    let span: Span | undefined;
    try {
      const at = parseTime(cut as string);
      span = { from: frameAt(sub(at, parseTime(t.before as string)), fps), to: frameAt(add(at, parseTime(t.after as string)), fps) };
    } catch {
      // No such clip, or a time it can't read: wherever its clips show, and the engine's.
    }
    const mixes = clips.some((c) => (c.id === t.from || c.id === t.to) && clear(String(c.media)));
    put(t, !mixes && !!span && !!from && !!to && !engines.has(from) && !engines.has(to), span);
  }

  for (const item of items) {
    for (const [, name] of item.json.matchAll(/"([^"\\]+)"/g)) {
      const other = byId.get(name!);
      if (other && other !== item && !item.refs.includes(other)) item.refs.push(other);
    }
  }
  // No time of its own: wherever what it names shows, or everywhere.
  for (const { item, draws } of loose) {
    const known = item.refs.filter((r) => Number.isFinite(r.from));
    if (known.length) {
      item.from = Math.min(...known.map((r) => r.from));
      item.to = Math.max(...known.map((r) => r.to));
    }
    if (!draws) spans.push({ from: item.from, to: item.to });
  }

  // More pictures at once than the viewer decodes. They only pile up where one starts.
  const times = clips.map(timed).filter((s) => s !== null);
  for (const s of times) if (times.filter((o) => o.from <= s.from && o.to > s.from).length > MAX_LAYERS) spans.push(s);

  const rest = (o: Json, drop: string[]) => Object.fromEntries(Object.entries(o).filter(([k, v]) => !drop.includes(k) && !none(v)));
  const base = { state: rest(state, ["timeline", "layers", "layer_groups", "moments", "name"]), timeline: rest(timeline, tracksKnown ? [...NOT_PICTURE, "video_tracks"] : NOT_PICTURE), captions: captions && rest(captions, ["cues", "locked", "source"]) };
  if (!only(base.state, ["canvas"]) || !only(base.timeline, ["frame_rate"])) spans.push(ALWAYS);
  const common = JSON.stringify(base);

  return {
    engineOnly: (from, to) => spans.some((s) => s.from < to && s.to > from),
    key(from, to) {
      const seen = new Set<Item>();
      const add = (i: Item) => {
        if (seen.has(i)) return;
        seen.add(i);
        i.refs.forEach(add);
      };
      for (const i of items) if (i.from < to && i.to > from) add(i);
      // In the state's own order: it is the paint order.
      return hash([common, `${from}-${to}`, ...items.filter((i) => seen.has(i)).map((i) => i.json)]);
    },
  };
}
