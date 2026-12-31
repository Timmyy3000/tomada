import { isExit, retimed, type LayerChange, type Retime } from "../../domain/layerEdits";
import type { Separator } from "../../domain/count";
import type { EngineEase, EngineLayerKeyValue, EngineNumber, EngineOp, EngineTie, Time } from "./wire";
import { EngineError } from "./mcp";
import { add, eq, formatTime, frameAt, frameTime, parseTime, rational, sub, toNumber, type Rational } from "./time";
import { laneKey, lanesOf, movesOf, type RawFigure, type Channel, type RawLane, type RawMotion } from "./layerMotion";

/** What parts thousands, as the engine writes it. */
export const SEPARATORS = { none: undefined, comma: ",", point: ".", space: " " } as const satisfies Record<Separator, EngineNumber["separator"]>;

/** A text or vector layer as project_status has it: the parts these edits need. */
export interface RawLayer {
  id: string;
  kind?: string;
  text?: string;
  number?: EngineNumber | null;
  word_times?: Time[];
  color?: string;
  opacity?: number;
  x?: number;
  y?: number;
  size_px?: number;
  tracking_px?: number;
  scale?: number;
  start?: Time;
  duration?: Time | null;
  motion?: RawMotion;
  blend?: string;
  figure?: RawFigure | null;
  start_on?: EngineTie;
  end_on?: EngineTie;
  /** With `scene` (0.100.0) it goes with the camera of that 3D scene, and its own place doesn't count. */
  follow?: { clip?: string; scene?: string } | null;
  keyframes?: { property: string; part?: string; effect?: string; param?: string; keys: { at: Time; value: EngineLayerKeyValue; ease?: EngineEase; on?: EngineTie }[] }[];
}

/** Places to a thousandth of a pixel; factors to nine digits, as a small drawing's is all in its decimals. */
const round = (v: number) => Math.round(v * 1000) / 1000;
const factor = (v: number) => Number(v.toPrecision(9));
/** The engine takes times to a millionth of a second. Down to one: a thing that begins on a frame still does. */
const say = (r: Rational) => formatTime(r.d <= 1000000n ? r : rational(r.n >= 0n ? (r.n * 1000000n) / r.d : -((-r.n * 1000000n + r.d - 1n) / r.d), 1000000n));
const near = (a: number, b: number) => Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a));

type Key = NonNullable<RawLayer["keyframes"]>[number]["keys"][number];

/**
 * One layer's change as engine ops, from what the engine has now. What stays as it is is left out: the engine refuses
 * an edit that changes nothing, and the whole group's with it.
 */
export function layerOps({ id, patch: p }: LayerChange, stored: RawLayer | undefined, fps: Rational, /** Moments that move as much as the layer does. */ along: (moment: string) => boolean = () => false): EngineOp[] {
  if (!stored) throw new EngineError("not_found", "It isn’t in the project any more.");
  const raw: RawLayer = { ...stored, keyframes: lanesOf(stored) };
  // A 3D scene and the like have no numbers of their own: what can be changed of them by hand is in keys.
  const own_ = !raw.kind || raw.kind === "text" || raw.kind === "title" || raw.kind === "vector";
  const text = own_ && raw.kind !== "vector";
  const ops: EngineOp[] = [];
  const lane = (property: string) => raw.keyframes?.find((l) => laneKey(l) === property)?.keys ?? [];
  const [x, y, was] = [raw.x ?? 0, raw.y ?? 0, raw.scale ?? 1];
  const grow = p.grow ?? (p.placed !== undefined ? p.placed / was : 1);
  const to = { x: p.x === undefined ? x : round(p.x), y: p.y === undefined ? y : round(p.y) };

  if (p.letGo) ops.push({ op: "set_layer", layer: id, follow: null });
  else if (raw.follow?.scene) {
    if (grow === 1 && (to.x !== x || to.y !== y)) throw EngineError.own("invalid_op", "It’s held at a point in a 3D scene. Let go of it to move it, or ask the chat.");
    // It grows about its point: its own place doesn't count, and is where it goes back to once it is let go.
    Object.assign(to, { x, y });
  }

  const lanes = new Map<string, Key[]>();
  const own: Record<string, string | number | EngineNumber | Time[]> = {};
  const put = (key: string, now: string | number | undefined, then: string | number | undefined) => {
    if (then !== undefined && then !== now) own[key] = then;
  };
  if (own_) {
    put("x", x, to.x);
    put("y", y, to.y);
  }
  const faded = lane("opacity");
  if (!own_ && p.opacity !== undefined && faded.length < 2) {
    const value = factor(p.opacity / 100);
    if (near(value, 1)) faded.length && ops.push({ op: "clear_keyframes", layer: id, property: "opacity" });
    else if (value !== faded[0]?.value) lanes.set("opacity", [{ at: "0", ...faded[0], value, ease: "linear" }]);
  }
  if (own_ && p.opacity !== undefined && !near(p.opacity / 100, raw.opacity ?? 1)) put("opacity", raw.opacity ?? 1, factor(p.opacity / 100));
  if (text) {
    put("text", raw.text, p.words);
    // While it has colour keys its own colour isn't used: one key is that colour, and more are an animation, which stays.
    const tints = lane("color");
    if (!tints.length) put("color", raw.color?.toLowerCase(), p.color);
    else if (tints.length === 1 && p.color !== undefined && p.color !== String(tints[0]!.value).toLowerCase()) lanes.set("color", [{ ...tints[0]!, value: p.color }]);
    put("size_px", raw.size_px, p.size !== undefined ? round(p.size) : raw.size_px && round(raw.size_px * grow));
    put("tracking_px", raw.tracking_px, p.tracking !== undefined ? round(p.tracking) : raw.tracking_px && round(raw.tracking_px * grow));
  } else if (own_ && grow !== 1) put("scale", was, factor(was * grow));
  if (text && p.arrives) {
    const was = raw.word_times ?? [];
    // One that stays keeps the engine's own time, which can be between two frames.
    const is = p.arrives.map((t, i) => (was[i] !== undefined && Math.abs(toNumber(parseTime(was[i]!)) * toNumber(fps) - t) < 1e-6 ? was[i]! : say(frameTime(Math.round(t), fps))));
    if (JSON.stringify(is) !== JSON.stringify(was)) own.word_times = is;
  }
  if (raw.number && p.count) {
    const { decimals, separator, from, to: last, takes } = p.count;
    const now = raw.number;
    // It is replaced whole, and a separator is taken away by leaving it out.
    const { separator: parted, ...rest } = { ...now, ...(decimals === undefined ? {} : { decimals }) };
    const by = separator === undefined ? parted : SEPARATORS[separator];
    if (now.decimals !== rest.decimals || by !== now.separator) own.number = { ...rest, ...(by ? { separator: by } : {}) };
    if (from !== undefined || last !== undefined || takes !== undefined) {
      const was = lane("number");
      const is = counting(was, now.value ?? 0, { from, to: last, takes }, fps);
      if (JSON.stringify(is) !== JSON.stringify(was)) lanes.set("number", is);
    }
  }
  if (Object.keys(own).length) ops.push(text ? { op: "update_text", id, ...own } : { op: "update_vector", id, ...own });

  // Its position keys say where it is, in the same units: they go along.
  const path = lane("position") as (Key & { value: { x: number; y: number } })[];
  let keys: Key[] = path;
  if (path.length && p.path?.length === path.length) keys = path.map((k, i) => ({ ...k, value: { x: round(p.path![i]!.x), y: round(p.path![i]!.y) } }));
  else if (path.length && (to.x !== x || to.y !== y || grow !== 1)) keys = path.map((k) => ({ ...k, value: { x: round(to.x + (k.value.x - x) * grow), y: round(to.y + (k.value.y - y) * grow) } }));
  if (JSON.stringify(keys) !== JSON.stringify(path)) lanes.set("position", keys);

  // One key is a fixed value: of the scale about its middle, on top of a drawing's own, which can differ by direction.
  const fixed = lane("scale");
  if (p.scale !== undefined && fixed.length < 2) {
    const key = fixed[0]?.value ?? 1;
    const [w, h] = typeof key === "number" ? [key, key] : [(key as { x: number }).x, (key as { y: number }).y];
    const base = text ? 1 : was * grow;
    const by = p.scale / 100 / base / w;
    const [kx, ky] = [factor(w * by), factor(h * by)];
    const value = near(kx, ky) ? kx : { x: kx, y: ky };
    if (typeof value === "number" && near(value, 1)) fixed.length && ops.push({ op: "clear_keyframes", layer: id, property: "scale" });
    else if (!near(kx, w) || !near(ky, h)) lanes.set("scale", [{ at: "0", ...fixed[0], value, ease: "linear" }]);
  }
  const turned = lane("rotation");
  if (p.turn !== undefined && turned.length < 2) {
    const value = round(p.turn);
    if (value === 0) turned.length && ops.push({ op: "clear_keyframes", layer: id, property: "rotation" });
    else if (value !== turned[0]?.value) lanes.set("rotation", [{ at: "0", ...turned[0], value, ease: "linear" }]);
  }

  // The layer's own time, or its motion's, which set_layer makes its own. Exact, so a move leaves its length alone.
  const timed = raw.start != null || raw.duration != null ? raw : (raw.motion ?? {});
  const began = parseTime(timed.start ?? 0);
  const lasted = timed.duration == null ? null : parseTime(timed.duration);
  if (p.shift || p.start !== undefined || p.end !== undefined) {
    let start = p.start !== undefined ? frameTime(p.start, fps) : add(began, frameTime(p.shift ?? 0, fps));
    // One that begins between two frames would begin just before the film.
    if (start.n < 0n) start = rational(0n);
    const ended = lasted && add(began, lasted);
    const end = p.end !== undefined ? frameTime(p.end, fps) : p.shift ? ended && add(ended, frameTime(p.shift, fps)) : ended;
    const length = end && sub(end, start);
    const [starts, stays] = [!eq(start, began), length && !(lasted && eq(length, lasted))];
    // An end that hangs on a moment stays there when only the start is given.
    const whole = stays || (starts && length && raw.end_on);
    if (starts || stays) ops.push({ op: "set_layer", layer: id, ...(starts ? { start: say(start) } : {}), ...(whole ? { duration: say(length as Rational) } : {}) });
  }
  if (p.retime) ops.push(...retime(id, raw, p.retime, { began, lasted, start: p.start, length: p.end === undefined && p.start === undefined ? null : true }, lanes, fps));
  if (p.part) {
    const { id: part, set } = p.part;
    const now = "video" in set ? { video: { media: set.video, ...(set.again ? { from: null } : {}) } } : "material" in set ? { materials: { [set.material]: { color: set.color } } } : { color: set.color };
    ops.push({ op: "set_scene", layer: id, scene: { parts: { [part]: now } } });
  }
  if (p.blend && p.blend !== (raw.blend ?? "normal")) ops.push({ op: "set_layer", layer: id, blend: p.blend });
  const wish = p.start !== undefined ? frameTime(p.start, fps) : add(began, frameTime(p.shift ?? 0, fps));
  const begins = wish.n < 0n ? rational(0n) : wish;
  // Left as they are, keys that hang on a moment would stay at it when the layer goes.
  if (!eq(began, begins)) for (const l of raw.keyframes ?? []) if (!lanes.has(laneKey(l)) && l.keys.some((k) => k.on && !along(k.on.moment))) lanes.set(laneKey(l), l.keys);
  for (const [key, k] of lanes) {
    const { property = key, part, effect, param } = raw.keyframes?.find((l) => laneKey(l) === key) ?? {};
    ops.push({ op: "set_keyframes", layer: id, property, ...(part ? { part } : {}), ...(effect ? { effect } : {}), ...(param ? { param } : {}), keys: k.map((one) => (one.on && along(one.on.moment) ? one : retied(one, lane(key), began, begins))) });
  }
  return ops;
}

/** A key that hangs on a moment and was put elsewhere by hand stays on it, at the new distance: with both given, the engine goes by the moment. */
function retied(key: Key, before: readonly Key[], began: Rational, begins: Rational): Key {
  const was = key.on && before.find((k) => k.on?.moment === key.on!.moment && (k.on.offset ?? 0) === (key.on!.offset ?? 0));
  if (!was) return key;
  const by = sub(add(begins, parseTime(key.at)), add(began, parseTime(was.at)));
  return by.n === 0n ? key : { ...key, on: { moment: key.on!.moment, offset: say(add(parseTime(key.on!.offset ?? 0), by)) } };
}

/** The keys of a number that counts from, to and for as long as is asked; what is not asked stays, also keys in between. */
function counting(keys: Key[], value: number, { from, to, takes }: { from: number | undefined; to: number | undefined; takes: number | undefined }, fps: Rational): Key[] {
  const first = keys[0] ?? { at: "0", value, ease: "linear" as const };
  const last = keys.length > 1 ? keys.at(-1)! : { ...first, ease: "ease_out" as const };
  const [a, b] = [parseTime(first.at), parseTime(last.at)];
  const span = takes === undefined ? sub(b, a) : frameTime(Math.max(1, takes), fps);
  const ends = { first: { ...first, value: from ?? first.value }, last: { ...last, at: say(add(a, span)), value: to ?? last.value } };
  // Nowhere to count to: it stands still.
  if (span.n === 0n) return [{ ...ends.first, value: to ?? from ?? first.value }];
  const pace = keys.length > 2 ? toNumber(span) / toNumber(sub(b, a)) : 1;
  const between = keys.slice(1, -1).map((k) => (pace === 1 ? k : { ...k, at: say(add(a, rational(BigInt(Math.round(toNumber(sub(parseTime(k.at), a)) * pace * 1e6)), 1000000n))) }));
  return [ends.first, ...between, takes === undefined && keys.length > 1 ? { ...ends.last, at: last.at } : ends.last];
}

/** Moves what a trimmed layer does to where it belongs, on the layer's own clock. Fills `lanes` with keys that change. */
function retime(id: string, raw: RawLayer, r: Retime, was: { began: Rational; lasted: Rational | null; start: number | undefined; length: true | null }, lanes: Map<string, Key[]>, fps: Rational): EngineOp[] {
  const from = frameAt(was.began, fps);
  const starts = was.start ?? from;
  // By whole frames when nothing is squeezed, and then exact.
  const time = (frames: number) => rational(BigInt(Math.floor((frames / toNumber(fps)) * 1e6)), 1000000n);
  const moves = movesOf(raw as { text?: string; motion?: RawMotion; keyframes?: RawLane[] }, was.lasted, fps);
  const place = (m: { from: number; to: number }) => {
    const exit = isExit(from + m.from, from + m.to, r.out);
    /** When, on the layer's clock, something at `t` on its old one is. */
    return (t: Time): string => {
      const old = parseTime(t);
      if (r.pace === 1) return say(add(old, frameTime((exit ? r.to.end - r.end : r.to.start - r.start) - (starts - from), fps)));
      return say(time(retimed(from + toNumber(old) * toNumber(fps), exit, r) - starts));
    };
  };
  /** Squeezed to fit, a lane's keys would slip off the word they hang on: those stay, where that leaves the others in their order. */
  const onTheirMoments = (keys: Key[]): Key[] => {
    if (r.pace === 1 || !keys.some((k) => k.on)) return keys;
    const begins = was.start === undefined ? was.began : frameTime(was.start, fps);
    const length = toNumber(frameTime(r.to.end, fps)) - toNumber(begins);
    const stay = keys.map((k) => {
      const old = k.on && raw.keyframes!.flatMap((l) => l.keys).find((o) => o.on === k.on);
      return old ? { ...k, at: say(sub(add(was.began, parseTime(old.at)), begins)) } : k;
    });
    const at = stay.map((k) => toNumber(parseTime(k.at)));
    return at.every((t, i) => t >= 0 && t <= length && (i === 0 || t > at[i - 1]!)) ? stay : keys;
  };
  const changed = <T extends { at: Time }>(a: T[], b: T[]) => a.some((k, i) => !eq(parseTime(k.at), parseTime(b[i]!.at)));

  for (const l of raw.keyframes ?? []) {
    const mine = moves.filter((m) => m.lane === laneKey(l));
    if (!mine.length) continue;
    const before = lanes.get(laneKey(l)) ?? l.keys;
    const after = onTheirMoments(before.map((k, i) => ({ ...k, at: place(mine.find((m) => m.keys!.includes(i))!)(k.at) })));
    // On its clock and in order: two that fall together are one.
    const kept = after.filter((k, i) => parseTime(k.at).n >= 0n && !after.slice(i + 1).some((n) => toNumber(parseTime(n.at)) <= toNumber(parseTime(k.at))));
    if (kept.length && (kept.length !== before.length || changed(before, after))) lanes.set(laneKey(l), kept);
  }

  if (!raw.motion) return [];
  const motion = structuredClone(raw.motion) as RawMotion & { camera?: { scale?: Channel } };
  let differs = false;
  for (const m of moves) {
    if (m.track === undefined) continue;
    const channel = m.channel === "camera" ? motion.camera!.scale! : motion[m.channel as "depth"]!;
    const t = channel.tracks![m.track]!;
    const start = place(m)(t.start ?? "0");
    const squeezed = (v: Time | undefined) => (v === undefined || r.pace === 1 ? v : say(rational(BigInt(Math.floor(toNumber(parseTime(v)) * r.pace * 1e6)), 1000000n)));
    const now = { ...t, start, ...(t.duration !== undefined ? { duration: squeezed(t.duration)! } : {}), ...(t.stagger !== undefined ? { stagger: squeezed(t.stagger)! } : {}) };
    if (!eq(parseTime(start), parseTime(t.start ?? 0)) || now.duration !== t.duration || now.stagger !== t.stagger) differs = true;
    channel.tracks![m.track] = now;
  }
  if (!differs) return [];
  // The time is the layer's own from here on: set_layer has just made it so, or it was.
  const own = was.length || raw.start != null || raw.duration != null;
  if (own) {
    delete motion.start;
    delete motion.duration;
  }
  return [{ op: "set_motion", layer: id, motion }];
}
