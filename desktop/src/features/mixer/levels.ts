import { useEffect, useRef } from "react";
import { create } from "zustand";
import type { Track } from "../../domain/types";
import { ROLE_LABEL } from "../timeline/trackStyle";
import { readMeters, type MeterReading } from "../viewer/mixer";

/** The faders' range in dB. The engine takes -120..+24; the mixer offers the useful part. */
export const FADER_MIN = -60;
export const FADER_MAX = 12;
/**
 * Where `db` sits along a strip, 0..1 (19H): one −60…+12 scale for the fader's gain (dB) and the meter's level (dBFS), so
 * that 0 dB and 0 dBFS are the same place.
 */
export const scaleAt = (db: number) => Math.min(1, Math.max(0, (db - FADER_MIN) / (FADER_MAX - FADER_MIN)));
export const clampDb = (v: number) => Math.min(FADER_MAX, Math.max(FADER_MIN, Math.round(v * 2) / 2));
/** In what an edit is called: "+3", "-6.5". */
export const formatDb = (v: number) => (v > 0 ? `+${v}` : String(v === 0 ? 0 : v));
/** As the mixer shows it: "+3.0", "−6.5". */
export const dbText = (v: number) => `${v > 0 ? "+" : v < 0 ? "\u2212" : ""}${Math.abs(v).toFixed(1)}`;
/** "-6", "+3", "−6.5 dB" → dB, or null. */
export const parseDb = (text: string): number | null => {
  const m = /^\s*([+\u2212-]?\d+(?:[.,]\d+)?)\s*(?:db)?\s*$/i.exec(text);
  return m ? Number(m[1]!.replace(",", ".").replace("\u2212", "-")) : null;
};

/** The mixer as a right panel is on screen: the one in the timeline waits for it to go. */
export const useMixerPanel = create(() => ({ shown: false }));

/** A sound track by its role, with its place where there are two of that role. */
export const soundName = (t: Track, all: readonly Track[]) => (all.filter((x) => x.role === t.role).length > 1 ? `${ROLE_LABEL[t.role]} ${t.ref}` : ROLE_LABEL[t.role]);

/*
 * One reading per animation frame for everything that shows a level, while anything does. Each writes its own bar: no
 * component renders for it, and the timeline around them least of all.
 */
const listeners = new Set<(r: MeterReading) => void>();
let raf = 0;
const tick = () => {
  const r = readMeters();
  for (const f of listeners) f(r);
  raf = requestAnimationFrame(tick);
};
export function useMeters(onReading: (r: MeterReading) => void) {
  const latest = useRef(onReading);
  latest.current = onReading;
  useEffect(() => {
    const f = (r: MeterReading) => latest.current(r);
    listeners.add(f);
    if (listeners.size === 1) raf = requestAnimationFrame(tick);
    return () => {
      listeners.delete(f);
      if (!listeners.size) cancelAnimationFrame(raf);
    };
  }, []);
}
