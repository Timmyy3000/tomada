import { within, type LayerBar, type LayerGroup } from "./layers";
import type { LayerAct } from "./layerEdits";
import { placeOf } from "./layerEdits";
import { keysAt } from "./properties";
import type { Frames, Point, Sequence } from "./types";

/*
 * Where groups that move put what is in them, as the engine has it (src/pose.rs): each scales and turns about its anchor
 * and is moved, the innermost first. By this a hand's movement in the picture is turned back into the layers' own numbers.
 */

/** x' = a·x + c·y + e, y' = b·x + d·y + f */
type Affine = readonly [a: number, b: number, c: number, d: number, e: number, f: number];
const STILL: Affine = [1, 0, 0, 1, 0, 0];

const compose = (o: Affine, i: Affine): Affine => [o[0] * i[0] + o[2] * i[1], o[1] * i[0] + o[3] * i[1], o[0] * i[2] + o[2] * i[3], o[1] * i[2] + o[3] * i[3], o[0] * i[4] + o[2] * i[5] + o[4], o[1] * i[4] + o[3] * i[5] + o[5]];
const put = (m: Affine, p: Point): Point => ({ x: m[0] * p.x + m[2] * p.y + m[4], y: m[1] * p.x + m[3] * p.y + m[5] });

function back(m: Affine): Affine | null {
  const [a, b, c, d, e, f] = m;
  const det = a * d - b * c;
  if (Math.abs(det) < 1e-9) return null;
  return [d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det];
}

function mapOf(g: LayerGroup, frame: { width: number; height: number }, at: Frames): Affine {
  const value = (property: "position" | "scale" | "rotation") => {
    const keys = g.keyframes?.find((k) => k.property === property)?.keys;
    return keys?.length ? keysAt(keys, property, at) : undefined;
  };
  const by = (value("position") as Point | undefined) ?? { x: 0, y: 0 };
  const scale = value("scale") ?? 100;
  const [sx, sy] = typeof scale === "number" ? [scale / 100, scale / 100] : [scale.x / 100, scale.y / 100];
  const turn = (((value("rotation") as number | undefined) ?? 0) * Math.PI) / 180;
  const [sin, cos] = [Math.sin(turn), Math.cos(turn)];
  const [a, b, c, d] = [cos * sx, sin * sx, -sin * sy, cos * sy];
  const about = { x: frame.width / 2 + (g.anchor?.x ?? 0), y: frame.height / 2 + (g.anchor?.y ?? 0) };
  return [a, b, c, d, about.x + by.x - (a * about.x + c * about.y), about.y + by.y - (b * about.x + d * about.y)];
}

type Film = Pick<Sequence, "layerGroups" | "frame">;

/** Where the groups around `path`, and it itself, put things at a frame. */
export function groupsMap(film: Film, path: string | undefined, at: Frames): Affine {
  const around = (film.layerGroups ?? []).filter((g) => g.keyframes?.length && path !== undefined && within(path, g.path)).sort((a, b) => a.path.length - b.path.length);
  return around.reduce((m, g) => compose(m, mapOf(g, film.frame, at)), STILL);
}

/** How far a group turns what is in it, in degrees. */
export const turnOf = (m: Affine): number => (Math.atan2(m[1], m[0]) * 180) / Math.PI;

const CANT = "Its group stretches it here, so it can't be done by hand. Ask the agent.";

/**
 * What a hand did in the picture at frame `act.at`, as the same thing in the layers' own numbers. A whole group is moved
 * in the numbers of the group around it. Throws, in words for the person, where there is none.
 */
export function throughGroups(film: Film, bar: LayerBar, act: LayerAct, whole: boolean): LayerAct {
  if (!("at" in act) || act.at === undefined) return act;
  const paths = whole ? [bar.group!.includes("/") ? bar.group!.slice(0, bar.group!.lastIndexOf("/")) : undefined] : bar.layers.map((l) => l.group);
  const { at } = act;
  const maps = [...new Set(paths)].map((p) => groupsMap(film, p, at));
  const m = maps[0] ?? STILL;
  // Moved by different groups, there is no one way back for all of it.
  if (maps.some((o) => o.some((v, i) => Math.abs(v - m[i]!) > 1e-6))) throw new Error("Parts of it move with groups of their own. Change one of them at a time, or ask the agent.");
  const own = back(m);
  if (!own) throw new Error(CANT);
  const place = placeOf(bar);
  /** A point given from its place, as the hand has it. */
  const about = (p: Point): Point => {
    const q = put(own, { x: place.x + p.x, y: place.y + p.y });
    return { x: q.x - place.x, y: q.y - place.y };
  };
  if (act.do === "move") return { do: "move", dx: own[0] * act.dx + own[2] * act.dy, dy: own[1] * act.dx + own[3] * act.dy };
  if (act.do === "grow") return { do: "grow", by: act.by, about: about(act.about) };
  if (act.do === "turn" && "by" in act) {
    // Stretched more one way than the other, what is turned in it would not look turned.
    if (Math.abs(m[0] - m[3]) + Math.abs(m[1] + m[2]) > 1e-6 * (Math.abs(m[0]) + Math.abs(m[1]) + 1)) throw new Error(CANT);
    return { do: "turn", by: act.by, ...(act.about ? { about: about(act.about) } : {}), ...(act.mids ? { mids: act.mids } : {}) };
  }
  return act;
}
