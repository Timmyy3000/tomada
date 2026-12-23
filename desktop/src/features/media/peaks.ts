import { enginePeaks } from "../../adapter/peakSource";
import { offlineContext } from "../../adapter/probe";
import type { MediaAsset } from "../../domain/types";
import { asyncCache, type Entry } from "./asyncCache";

/**
 * Sound level summary of a file: `rate` buckets per second, each the loudest |sample| across channels,
 * quantised to 16 bits (1 = 32767; a step is about −90 dBFS, well under the −60 dBFS floor).
 * 1000 buckets a second (16 or 8 samples each, see decodeRate) holds up to about 1000 px a second;
 * 30 minutes is 3.6 MB.
 */
export interface Peaks {
  rate: number;
  peak: Int16Array;
  /** Source seconds of the first bucket (engine media_peaks source_start); absent is 0. */
  start?: number;
}

export const PEAK_RATE = 1000;
const FULL = 32767;
/** Decoding needs the whole file in memory: skip waveforms above this rather than stall the app. */
const MAX_FILE_BYTES = 512 * 1024 * 1024;
/** Decoded at 8 kHz, an hour of stereo is about 230 MB: stop well short. */
const MAX_SECONDS = 30 * 60;
/**
 * The decode rate: 16 kHz up to 10 minutes (it keeps consonants and transients 8 kHz loses), 8 kHz above that or
 * when the length isn't known, so memory stays under ~120 MB either way.
 * ponytail: a whole-file decode; engine media_peaks (full rate, streamed, cached) replaces this when it lands.
 */
export const decodeRate = (seconds: number | undefined) => (seconds !== undefined && seconds <= 10 * 60 ? 16000 : 8000);

/** Loudest |sample| per bucket over every channel. */
export function computePeaks(channels: ArrayLike<number>[], sampleRate: number, rate = PEAK_RATE): Peaks {
  const length = channels[0]?.length ?? 0;
  const per = Math.max(1, Math.round(sampleRate / rate));
  const n = Math.ceil(length / per);
  const peak = new Int16Array(n);
  for (let b = 0; b < n; b++) {
    let hi = 0;
    const end = Math.min(length, (b + 1) * per);
    for (const ch of channels) {
      for (let i = b * per; i < end; i++) {
        const v = Math.abs(ch[i]!);
        if (v > hi) hi = v;
      }
    }
    peak[b] = Math.round(Math.min(1, hi) * FULL);
  }
  return { rate: sampleRate / per, peak };
}

/** The loudest of each BLOCK buckets, made once per sound: a wide look then reads a few of these, not every bucket. */
const BLOCK = 32;
const blocks = new WeakMap<Peaks, Int16Array>();
function blocksOf(p: Peaks): Int16Array {
  let b = blocks.get(p);
  if (b) return b;
  b = new Int16Array(Math.ceil(p.peak.length / BLOCK));
  for (let i = 0; i < p.peak.length; i++) if (p.peak[i]! > b[(i / BLOCK) | 0]!) b[(i / BLOCK) | 0] = p.peak[i]!;
  blocks.set(p, b);
  return b;
}

/**
 * Height (0..1) of the loudest sample between two source times, or 0 for
 * silence and for times past the end of the sound.
 */
export function levelAt(p: Peaks, fromSec: number, toSec: number): number {
  const from = fromSec - (p.start ?? 0);
  // Before the file's first sample there is no sound to show.
  if (toSec <= (p.start ?? 0)) return 0;
  const a = Math.max(0, Math.floor(from * p.rate));
  const b = Math.min(p.peak.length, Math.max(a + 1, Math.ceil((toSec - (p.start ?? 0)) * p.rate)));
  let v = 0;
  let i = a;
  if (b - a > 2 * BLOCK) {
    const whole = blocksOf(p);
    for (; i % BLOCK; i++) if (p.peak[i]! > v) v = p.peak[i]!;
    for (; i + BLOCK <= b; i += BLOCK) if (whole[i / BLOCK]! > v) v = whole[i / BLOCK]!;
  }
  for (; i < b; i++) if (p.peak[i]! > v) v = p.peak[i]!;
  return v / FULL;
}

/** Peak amplitude at and below which a waveform shows nothing: −60 dBFS. */
export const FLOOR = 0.001;
/**
 * Waveform height (0..1) for a linear peak (UX, design system 09): the square root of the amplitude
 * above the floor, so quiet speech stays visible. Nothing at or below −60 dBFS, full at 0 dBFS; the same
 * scale on every clip, never normalised.
 */
export function barHeight(level: number): number {
  return Math.sqrt(Math.max(0, Math.min(1, (Math.abs(level) - FLOOR) / (1 - FLOOR))));
}

async function decodePeaks(url: string): Promise<Peaks> {
  const engine = enginePeaks.get(url);
  if (engine) return engine();
  const ctx = offlineContext(decodeRate(lengths.get(url)));
  if (!ctx) throw new Error("No WebAudio");
  const res = await fetch(url);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  const declared = Number(res.headers.get("content-length") ?? 0);
  if (declared > MAX_FILE_BYTES) {
    void res.body?.cancel();
    throw new Error("Too big to decode");
  }
  const bytes = await res.arrayBuffer();
  if (bytes.byteLength > MAX_FILE_BYTES) throw new Error("Too big to decode");
  const buf = await ctx.decodeAudioData(bytes);
  if (buf.duration > MAX_SECONDS) throw new Error("Too long to decode");
  const channels = Array.from({ length: buf.numberOfChannels }, (_, i) => buf.getChannelData(i));
  return computePeaks(channels, buf.sampleRate);
}

/** Decoding takes longer for longer sound: 10 s plus 1 s a minute, at most 60 s. Unknown length: the most. */
export const peaksTimeoutMs = (seconds: number | undefined) => (seconds === undefined ? 60_000 : Math.min(60_000, 10_000 + Math.ceil(seconds / 60) * 1000));
const lengths = new Map<string, number>();
const cache = asyncCache(decodePeaks, 2, (url) => peaksTimeoutMs(lengths.get(url)));

/** The URL to decode for `asset`'s waveform, or null when it has no sound to show. */
export function peaksKey(asset: MediaAsset | undefined): string | null {
  if (!asset?.url || !asset.hasAudio || asset.status !== "ready") return null;
  if (asset.kind !== "audio" && asset.kind !== "video") return null;
  return asset.url;
}

/** Real peaks for `asset`, decoded once per session in the background. Null until they exist. `low`: after the timeline's. */
export function usePeaks(asset: MediaAsset | undefined, fps?: number, low = false): Peaks | null {
  const key = peaksKey(asset);
  if (key && fps) lengths.set(key, asset!.duration / fps);
  const e: Entry<Peaks> | null = cache.use(key, low);
  return e?.state === "ready" ? e.value : null;
}

export const peaksCache = cache;
