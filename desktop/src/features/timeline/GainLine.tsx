import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type SVGProps } from "react";
import { PointerReadout } from "../../components/PointerReadout";
import type { EditOp } from "../../domain/edits";
import type { ClipLevels, LevelChange } from "../../domain/mix";
import type { Id } from "../../domain/types";
import { dbOfT, gainPoints, gainY, limitChange, tOfDb } from "./gainMath";
import styles from "./Timeline.module.css";

/** The volume range Properties uses (domain/properties RANGES.volume). */
const MIN_DB = -60;
const MAX_DB = 24;
/** Within this of 0 dB a drag snaps to it. */
const SNAP_DB = 0.5;
/** Bands shorter than this drag at half speed, for fine control in small lanes. */
const FINE_BELOW = 30;
/** Pixels a press travels before it drags the line; a shorter press is a click on the clip. */
const CLICK_SLOP = 4;

type Kind = "clip" | "level" | "start" | "end" | "ramp" | "keyed";
interface Drag {
  kind: Kind;
  id?: string;
  x0: number;
  y0: number;
  /** Where the pointer is now. */
  x: number;
  y: number;
  lv: ClipLevels;
  /** Past the click slop: the press is a drag. */
  moved?: boolean;
}

/** "+3 dB", "−6.5 dB". */
export const fmt = (db: number) => {
  const v = Math.round(db * 10) / 10;
  return `${v > 0 ? "+" : v < 0 ? "\u2212" : ""}${Math.abs(v)} dB`;
};

/**
 * 10D: a sound clip's volume line over its waveform: the clip's gain, and each level change as a plateau with ramps.
 * A selected clip has it, and the one pointed at. The flat line drags the whole clip's gain, a plateau its change's
 * relative gain, outer dots its edges and inner dots both ramps together. One edit per drag; Escape cancels.
 * Where keyframes set the clip's level, the line only shows its course, and a press on it says so.
 */
export function GainLine({
  clipId,
  levels,
  duration,
  pps,
  width,
  top,
  bottom,
  editable,
  onCommit,
  onSelect,
}: {
  clipId: Id;
  levels: ClipLevels;
  /** The clip's length in seconds. */
  duration: number;
  /** Pixels a second, as the waveform draws. */
  pps: number;
  width: number;
  top: number;
  bottom: number;
  editable: boolean;
  onCommit: (op: EditOp, label: string) => void;
  /** A plain click on the line selects the clip, as a click anywhere else on it does. */
  onSelect?: () => void;
}) {
  const [drag, setDrag] = useState<Drag | null>(null);
  const cancelled = useRef(false);
  /** Which inner dot a ramp drag began on: the right one mirrors. */
  const rightRamp = useRef(false);
  const lv = drag?.lv ?? levels;
  const X = (sec: number) => sec * pps;
  const Y = (db: number) => gainY(db, top, bottom);
  const path = gainPoints(lv, duration)
    .map(([s, db], i) => `${i ? "L" : "M"}${X(s).toFixed(2)} ${Y(db).toFixed(2)}`)
    .join(" ");

  useEffect(() => {
    if (!drag) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      cancelled.current = true;
      setDrag(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [drag]);

  const begin = (kind: Kind, id?: string) => (e: ReactPointerEvent<SVGElement>) => {
    if (e.button !== 0) return;
    // Alt references, Shift/Ctrl/Cmd add to the selection: those clicks belong to the clip.
    if (e.altKey || e.shiftKey || e.ctrlKey || e.metaKey) return;
    e.stopPropagation();
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    cancelled.current = false;
    setDrag({ kind, ...(id ? { id } : {}), x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, lv: levels });
  };

  const move = (e: ReactPointerEvent<SVGElement>) => {
    if (!drag) return;
    if (drag.kind === "keyed") return setDrag({ ...drag, x: e.clientX, y: e.clientY });
    if (!drag.moved && Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < CLICK_SLOP) return;
    drag.moved = true;
    const [x, y] = [e.clientX, e.clientY];
    const band = bottom - top;
    const change = levels.gains.find((g) => g.id === drag.id);
    if (drag.kind === "clip" || drag.kind === "level") {
      // Relative to where the drag began, so pointer down never jumps; fine at half speed in a small lane.
      const k = band < FINE_BELOW ? 0.5 : 1;
      const from = drag.kind === "clip" ? levels.gainDb : levels.gainDb + change!.gainDb;
      const total = dbOfT(tOfDb(from) + ((e.clientY - drag.y0) / band) * k);
      let v = drag.kind === "clip" ? total : total - levels.gainDb;
      v = Math.round(Math.min(MAX_DB, Math.max(MIN_DB, v)) * 10) / 10;
      if (Math.abs(v) < SNAP_DB) v = 0;
      setDrag({ ...drag, x, y, lv: drag.kind === "clip" ? { ...levels, gainDb: v } : withChange(levels, { ...change!, gainDb: v }) });
      return;
    }
    const g = change!;
    const dx = (e.clientX - drag.x0) / pps;
    // Both ramps move together: the right inner dot lengthens them as it moves left, mirrored.
    const value = drag.kind === "start" ? g.offset + dx : drag.kind === "end" ? g.offset + g.duration + dx : g.ramp + (rightRamp.current ? -dx : dx);
    const next = limitChange(g, drag.kind, value, levels.gains.filter((o) => o.id !== g.id), duration);
    setDrag({ ...drag, x, y, lv: withChange(levels, next) });
  };

  const end = () => {
    const d = drag;
    setDrag(null);
    if (!d || cancelled.current) return;
    if (!d.moved || d.kind === "keyed") return onSelect?.();
    if (d.kind === "clip") {
      if (d.lv.gainDb !== levels.gainDb) onCommit({ type: "clipGain", clipId, gainDb: d.lv.gainDb }, `Change clip volume to ${fmt(d.lv.gainDb)}`);
      return;
    }
    const before = levels.gains.find((g) => g.id === d.id)!;
    const after = d.lv.gains.find((g) => g.id === d.id)!;
    if (before.offset === after.offset && before.duration === after.duration && before.gainDb === after.gainDb && before.ramp === after.ramp) return;
    onCommit({ type: "levelChange", clipId, change: { ...after, id: d.id! } }, "Change volume");
  };

  const handlers = (kind: Kind, id?: string, right = false) =>
    editable
      ? {
          onPointerDown: (e: ReactPointerEvent<SVGElement>) => {
            rightRamp.current = right;
            begin(kind, id)(e);
          },
          onPointerMove: move,
          onPointerUp: end,
          onPointerCancel: () => setDrag(null),
        }
      : {};

  // The flat line's hit segments: the clip's gain outside every change.
  const flats: [number, number][] = [];
  let at = 0;
  for (const g of lv.gains) {
    flats.push([at, g.offset]);
    at = g.offset + g.duration;
  }
  flats.push([at, duration]);
  const change = drag && lv.gains.find((g) => g.id === drag.id);

  return (
    <>
    <svg className={styles.gain} width={width} height={bottom + 2} data-editable={editable || undefined} aria-hidden>
      <path className={styles.gainPath} d={path} />
      {editable && lv.keys && <path className={styles.gainHit} d={path} fill="none" data-gain="keyed" {...handlers("keyed")} />}
      {editable &&
        !lv.keys &&
        flats
          .filter(([a, b]) => b > a)
          .map(([a, b]) => <line key={`f${a}`} className={styles.gainHit} x1={X(a)} x2={X(b)} y1={Y(lv.gainDb)} y2={Y(lv.gainDb)} data-gain="clip" {...handlers("clip")} />)}
      {lv.gains.map((g) => {
        if (!g.id || lv.keys) return null;
        const plateau = lv.gainDb + g.gainDb;
        const e0 = g.offset;
        const e1 = g.offset + g.duration;
        return (
          <g key={g.id}>
            {editable && <line className={styles.gainHit} x1={X(e0 + g.ramp)} x2={X(e1 - g.ramp)} y1={Y(plateau)} y2={Y(plateau)} data-gain="level" {...handlers("level", g.id)} />}
            <Dot x={X(e0)} y={Y(lv.gainDb)} edge="start" {...handlers("start", g.id)} />
            <Dot x={X(e1)} y={Y(lv.gainDb)} edge="end" {...handlers("end", g.id)} />
            {/* At zero ramp the step is vertical and each side shows its one edge handle. */}
            {g.ramp > 0 && <Dot x={X(e0 + g.ramp)} y={Y(plateau)} edge="ramp" {...handlers("ramp", g.id)} />}
            {g.ramp > 0 && <Dot x={X(e1 - g.ramp)} y={Y(plateau)} edge="ramp" {...handlers("ramp", g.id, true)} />}
          </g>
        );
      })}
    </svg>
    {drag?.kind === "keyed" && (
      <PointerReadout x={drag.x} y={drag.y} detail="Ask your agent to change it">
        Keyframes set this volume
      </PointerReadout>
    )}
    {drag && drag.kind !== "keyed" && (
      <PointerReadout x={drag.x} y={drag.y} detail={change && `${fmt(lv.gainDb + change.gainDb)} total`}>
        {change ? `${fmt(change.gainDb)} change` : fmt(lv.gainDb)}
      </PointerReadout>
    )}
    </>
  );
}

function Dot({ x, y, edge, ...rest }: { x: number; y: number; edge: "start" | "end" | "ramp" } & SVGProps<SVGCircleElement>) {
  return <circle className={styles.gainKey} cx={x} cy={y} r={4.5} data-gain={edge} {...rest} />;
}

function withChange(lv: ClipLevels, g: LevelChange): ClipLevels {
  return { ...lv, gains: lv.gains.map((o) => (o.id === g.id ? g : o)) };
}
