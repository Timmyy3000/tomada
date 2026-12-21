import type { Frames } from "./types";

export const clampFrame = (f: number, min: Frames, max: Frames): Frames =>
  Math.min(Math.max(Math.round(f), min), max);

export const secondsToFrames = (s: number, fps: number): Frames => Math.round(s * fps);
export const framesToSeconds = (f: Frames, fps: number): number => f / fps;

/** Compact viewer readout: "0:12", "1:05:09". Floors to whole seconds. */
export function formatCompact(f: Frames, fps: number): string {
  const total = Math.floor(Math.max(0, f) / fps);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** Precise timeline timecode HH:MM:SS:FF. */
export function formatTimecode(f: Frames, fps: number): string {
  const frames = Math.max(0, Math.round(f));
  const rate = Math.round(fps);
  const ff = frames % rate;
  const total = Math.floor(frames / rate);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(Math.floor(total / 3600))}:${p(Math.floor((total % 3600) / 60))}:${p(total % 60)}:${p(ff)}`;
}

/** Human duration for lists: "8 s", "1 min 12 s", "2 min". */
export function formatDuration(f: Frames, fps: number): string {
  const total = Math.round(f / fps);
  if (total < 60) return `${total} s`;
  const m = Math.floor(total / 60);
  const s = total % 60;
  return s === 0 ? `${m} min` : `${m} min ${s} s`;
}

/** Ruler label "0:04" style for tick marks. */
export function formatRuler(f: Frames, fps: number): string {
  const total = Math.round(f / fps);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** Parse "0:11" or "1:02:03" into frames; null when invalid. */
export function parseClock(text: string, fps: number): Frames | null {
  const parts = text.trim().split(":");
  if (parts.length < 2 || parts.length > 3 || parts.some((p) => !/^\d+$/.test(p))) return null;
  const nums = parts.map(Number);
  const seconds = nums.reduce((acc, n) => acc * 60 + n, 0);
  return secondsToFrames(seconds, fps);
}

/** Pick a ruler tick interval (seconds) so labels stay ≥ minPx apart. */
export function tickStepSeconds(pxPerSecond: number, minPx = 56): number {
  const steps = [0.5, 1, 2, 4, 5, 10, 15, 30, 60, 120, 300];
  return steps.find((s) => s * pxPerSecond >= minPx) ?? 600;
}

/** "1 frame", "12 frames". */
export const framesText = (n: number): string => `${n} ${n === 1 ? "frame" : "frames"}`;

/** The dot between facts in a line ("MP4 · H.264"), with the frames' wider spacing: an en space each side. */
export const SEP = "\u2002·\u2002";
