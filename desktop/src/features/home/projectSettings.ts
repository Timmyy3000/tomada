import type { SettingsPatch } from "../../domain/edits";
import type { Sequence } from "../../domain/types";

/** What the project settings dialog edits (group 23). Text fields are kept as typed until they're submitted. */
export interface SettingsDraft {
  name: string;
  width: string;
  height: string;
  /** Exact: "30", "30000/1001". */
  rate: string;
  audioRate: number;
  /** As typed: "", "00:30". */
  target: string;
}

export const CANVAS_PRESETS: [number, number][] = [
  [3840, 2160],
  [1920, 1080],
  [1280, 720],
  [1080, 1920],
  [1080, 1080],
];
export const FRAME_RATES: { value: string; label: string }[] = [
  { value: "24000/1001", label: "23.976 fps" },
  { value: "24", label: "24 fps" },
  { value: "25", label: "25 fps" },
  { value: "30000/1001", label: "29.97 fps" },
  { value: "30", label: "30 fps" },
  { value: "50", label: "50 fps" },
  { value: "60000/1001", label: "59.94 fps" },
  { value: "60", label: "60 fps" },
];
export const AUDIO_RATES = [44100, 48000, 96000];
export const audioLabel = (r: number) => `${r / 1000} kHz`;
/** A rate not in the list (an older project's), named so it can stay chosen. */
export const rateLabel = (rate: string) => FRAME_RATES.find((r) => r.value === rate)?.label ?? `${+(rateNumber(rate).toFixed(3))} fps`;
const rateNumber = (rate: string) => {
  const [n, d = "1"] = rate.split("/");
  return Number(n) / Number(d);
};

/** The engine's canvas limits (0.24 set_canvas, project_create). */
export const MIN_SIDE = 16;
export const MAX_SIDE = 4096;
/** The engine's target limit (0.24 set_target_duration). */
export const MAX_TARGET = 86400;

const gcd = (a: number, b: number): number => (b ? gcd(b, a % b) : a);
/** "16:9 · Landscape", "9:16 · Portrait", "1:1 · Square"; a ratio with large terms as "1.78:1". */
export function aspectText(w: number, h: number): string {
  const g = gcd(w, h);
  const [a, b] = [w / g, h / g];
  const ratio = a <= 32 && b <= 32 ? `${a}:${b}` : w >= h ? `${+(w / h).toFixed(2)}:1` : `1:${+(h / w).toFixed(2)}`;
  return `${ratio} · ${w === h ? "Square" : w > h ? "Landscape" : "Portrait"}`;
}

/** "00:30", "1:05", "90", "1:00:00" -> seconds; "" -> null; anything else -> NaN. */
export function parseTarget(text: string): number | null {
  const t = text.trim();
  if (!t) return null;
  if (!/^\d+(:\d{1,2}){0,2}$/.test(t)) return NaN;
  const parts = t.split(":").map(Number);
  if (parts.slice(1).some((p) => p > 59)) return NaN;
  return parts.reduce((acc, p) => acc * 60 + p, 0);
}
/** Seconds as "mm:ss", or "h:mm:ss" from an hour. */
export function formatTarget(s: number): string {
  const whole = Math.round(s);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const sec = whole % 60;
  const two = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(sec)}` : `${two(m)}:${two(sec)}`;
}

/** The draft for an open project, or the defaults for a new one (1920 × 1080, 30 fps, 48 kHz, no target). */
export function draftOf(name: string, seq?: Sequence): SettingsDraft {
  return {
    name,
    width: String(seq?.frame.width ?? 1920),
    height: String(seq?.frame.height ?? 1080),
    rate: seq ? (seq.rate ?? String(seq.fps)) : "30",
    audioRate: seq?.audioRate ?? 48000,
    target: seq?.target !== undefined ? formatTarget(seq.target) : "",
  };
}

export type Field = "name" | "width" | "height" | "target";
/** Plain-language errors by field, in the order a submit focuses them. */
export function validate(d: SettingsDraft): Partial<Record<Field, string>> {
  const out: Partial<Record<Field, string>> = {};
  if (!d.name.trim()) out.name = "Enter a project name.";
  else if (d.name.trim().length > 200) out.name = "Use 200 characters or fewer.";
  for (const k of ["width", "height"] as const) {
    const v = d[k].trim();
    if (!/^\d+$/.test(v) || Number(v) === 0) out[k] = "Enter a positive whole number.";
    else if (Number(v) < MIN_SIDE || Number(v) > MAX_SIDE) out[k] = `Use ${MIN_SIDE} to ${MAX_SIDE} pixels.`;
  }
  const t = parseTarget(d.target);
  if (t !== null && (Number.isNaN(t) || t === 0)) out.target = "Enter minutes and seconds, like 01:30.";
  else if (t !== null && t > MAX_TARGET) out.target = "Use 24 hours or less.";
  return out;
}

/** What Save changes sends: only what differs from `from`. Empty when nothing changed. */
export function patchOf(from: SettingsDraft, to: SettingsDraft): SettingsPatch {
  const p: SettingsPatch = {};
  if (to.name.trim() !== from.name.trim()) p.title = to.name.trim();
  if (Number(to.width) !== Number(from.width)) p.width = Number(to.width);
  if (Number(to.height) !== Number(from.height)) p.height = Number(to.height);
  if (to.rate !== from.rate) p.rate = to.rate;
  if (to.audioRate !== from.audioRate) p.audioRate = to.audioRate;
  const [a, b] = [parseTarget(from.target), parseTarget(to.target)];
  if (a !== b) p.target = b;
  return p;
}

/** A new project's settings from the dialog (the name goes separately). */
export function newSettings(d: SettingsDraft): Omit<SettingsPatch, "title"> {
  const target = parseTarget(d.target);
  return { width: Number(d.width), height: Number(d.height), rate: d.rate, audioRate: d.audioRate, ...(target ? { target } : {}) };
}
