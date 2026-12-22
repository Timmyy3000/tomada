import type { LayerChange } from "../../domain/layerEdits";
import type { EngineEase, EngineKeyValue, EngineOp, Time } from "./wire";
import { EngineError } from "./mcp";
import { add, formatTime, frameTime, parseTime, sub, type Rational } from "./time";
import type { RawMotion } from "./layerMotion";

/** A text or vector layer as project_status has it: the parts these edits need. */
export interface RawLayer {
  id: string;
  kind?: string;
  x?: number;
  y?: number;
  size_px?: number;
  tracking_px?: number;
  scale?: number;
  start?: Time;
  duration?: Time | null;
  motion?: RawMotion;
  keyframes?: { property: string; keys: { at: Time; value: EngineKeyValue; ease?: EngineEase }[] }[];
}

const round = (v: number) => Math.round(v * 1000) / 1000;

/** One layer's change as engine ops. Its place and keyframes are what the engine has now, not what is shown. */
export function layerOps({ id, patch: p }: LayerChange, raw: RawLayer | undefined, fps: Rational): EngineOp[] {
  if (!raw) throw new EngineError("not_found", "That text or graphic isn't in the project any more.");
  const text = raw.kind !== "vector";
  const ops: EngineOp[] = [];
  const grow = p.grow ?? 1;
  const [x, y] = [raw.x ?? 0, raw.y ?? 0];
  const place = { ...(p.x !== undefined ? { x: round(p.x) } : {}), ...(p.y !== undefined ? { y: round(p.y) } : {}) };
  const look = { ...place, ...(p.opacity !== undefined ? { opacity: round(p.opacity / 100) } : {}) };
  const own = text
    ? {
        ...look,
        ...(p.words !== undefined ? { text: p.words } : {}),
        ...(p.color !== undefined ? { color: p.color } : {}),
        ...(p.size !== undefined ? { size_px: round(p.size) } : grow !== 1 && raw.size_px ? { size_px: round(raw.size_px * grow) } : {}),
        ...(grow !== 1 && raw.tracking_px ? { tracking_px: round(raw.tracking_px * grow) } : {}),
      }
    : { ...look, ...(grow !== 1 ? { scale: round((raw.scale ?? 1) * grow) } : {}) };
  if (Object.keys(own).length) ops.push(text ? { op: "update_text", id, ...own } : { op: "update_vector", id, ...own });

  // Its keys say where it is, in the same units: they go along.
  const lane = (property: string) => raw.keyframes?.find((l) => l.property === property)?.keys;
  const path = lane("position");
  if (path?.length && Object.keys(place).length) {
    const to = (k: number, from: number, now: number | undefined) => round(now === undefined ? k : now + (k - from) * grow);
    ops.push({ op: "set_keyframes", layer: id, property: "position", keys: path.map((k) => ({ ...k, value: { x: to((k.value as { x: number }).x, x, p.x), y: to((k.value as { y: number }).y, y, p.y) } })) });
  }
  if (p.scale !== undefined) {
    // One key is a fixed scale about the middle; a drawing's own scale is what it is placed at.
    const value = round(p.scale / 100 / (text ? 1 : (raw.scale ?? 1)));
    if (value !== 1) ops.push({ op: "set_keyframes", layer: id, property: "scale", keys: [{ at: "0", value, ease: "linear" }] });
    else if (lane("scale")?.length) ops.push({ op: "clear_keyframes", layer: id, property: "scale" });
  }

  if (p.shift !== undefined || p.start !== undefined || p.end !== undefined) {
    // The layer's own time, or its motion's, which set_layer makes its own. Exact, so a move leaves its length alone.
    const own = raw.start != null || raw.duration != null ? raw : (raw.motion ?? {});
    const was = parseTime(own.start ?? 0);
    const start = p.start !== undefined ? frameTime(p.start, fps) : p.shift ? add(was, frameTime(p.shift, fps)) : was;
    const end = p.end !== undefined ? frameTime(p.end, fps) : own.duration != null && p.start !== undefined ? add(was, parseTime(own.duration)) : undefined;
    ops.push({ op: "set_layer", layer: id, ...(p.start !== undefined || p.shift ? { start: formatTime(start) } : {}), ...(end ? { duration: formatTime(sub(end, start)) } : {}) });
  }
  return ops;
}

