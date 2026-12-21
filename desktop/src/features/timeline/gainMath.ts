import type { ClipLevels, LevelChange } from "../../domain/mix";

/*
 * 10D clip volume line (UX, Alpha-UX/10D/index.md): gain in dB down the waveform band. t is the distance down the band
 * over its height, linear between these anchors; y = top + t × (bottom − top). Dragging inverts the same segments.
 */
const ANCHORS: readonly (readonly [db: number, t: number])[] = [
  [-60, 1],
  [-12, 0.88],
  [-6, 0.76],
  [0, 0.59],
  [6, 0.27],
  [12, 0.12],
  [24, 0],
];

/** Where `db` sits down the band, 0..1. Only the drawing is clamped at the ends; the value itself is kept. */
export function tOfDb(db: number): number {
  if (db <= ANCHORS[0]![0]) return 1;
  for (let i = 1; i < ANCHORS.length; i++) {
    const [d1, t1] = ANCHORS[i]!;
    if (db <= d1) {
      const [d0, t0] = ANCHORS[i - 1]!;
      return t0 + ((db - d0) / (d1 - d0)) * (t1 - t0);
    }
  }
  return 0;
}

/** The dB at `t` down the band: tOfDb's inverse, on the same segments. */
export function dbOfT(t: number): number {
  if (t >= 1) return ANCHORS[0]![0];
  for (let i = 1; i < ANCHORS.length; i++) {
    const [d1, t1] = ANCHORS[i]!;
    if (t >= t1) {
      const [d0, t0] = ANCHORS[i - 1]!;
      return d0 + ((t - t0) / (t1 - t0)) * (d1 - d0);
    }
  }
  return ANCHORS.at(-1)![0];
}

export const gainY = (db: number, top: number, bottom: number) => top + tOfDb(db) * (bottom - top);

const amp = (db: number) => 10 ** (db / 20);
const dbOf = (a: number) => 20 * Math.log10(a);
/** Points each ramp is drawn with: the engine's ramp is a straight line of amplitude, a curve in dB. */
const RAMP_STEPS = 8;

/**
 * The line in clip seconds and dB: the clip's gain, and each level change on top of it (its plateau at clip + change),
 * ramps sampled from the engine's linear amplitude interpolation. A ramp of 0 is a vertical step. Fades, ducking, track
 * and master are not on it.
 */
export function gainPoints(lv: ClipLevels, duration: number): [sec: number, db: number][] {
  const base = lv.gainDb;
  const pts: [number, number][] = [[0, base]];
  for (const g of lv.gains) {
    const end = g.offset + g.duration;
    const level = (w: number) => base + dbOf(1 + (amp(g.gainDb) - 1) * w);
    pts.push([g.offset, base]);
    if (g.ramp > 0) for (let k = 1; k <= RAMP_STEPS; k++) pts.push([g.offset + (g.ramp * k) / RAMP_STEPS, level(k / RAMP_STEPS)]);
    else pts.push([g.offset, base + g.gainDb]);
    if (g.ramp > 0) for (let k = RAMP_STEPS; k >= 1; k--) pts.push([end - (g.ramp * k) / RAMP_STEPS, level(k / RAMP_STEPS)]);
    else pts.push([end, base + g.gainDb]);
    pts.push([end, base]);
  }
  pts.push([duration, base]);
  return pts;
}

/**
 * Where a level change's edge or ramp may go while dragged (seconds on the clip clock): the opposite edge stays, the
 * interval stays at least twice its ramp, inside the clip and clear of its neighbours. Never alters another change.
 */
export function limitChange(g: LevelChange, kind: "start" | "end" | "ramp", value: number, others: LevelChange[], duration: number): LevelChange {
  const end = g.offset + g.duration;
  const before = Math.max(0, ...others.filter((o) => o.offset < g.offset).map((o) => o.offset + o.duration));
  const after = Math.min(duration, ...others.filter((o) => o.offset > g.offset).map((o) => o.offset));
  if (kind === "start") {
    const offset = Math.min(Math.max(value, before), end - 2 * g.ramp);
    return { ...g, offset, duration: end - offset };
  }
  if (kind === "end") {
    const to = Math.max(Math.min(value, after), g.offset + 2 * g.ramp);
    return { ...g, duration: to - g.offset };
  }
  return { ...g, ramp: Math.min(Math.max(0, value), g.duration / 2) };
}
