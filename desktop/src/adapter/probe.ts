import type { MediaAsset, MediaKind } from "../domain/types";
import { secondsToFrames } from "../domain/time";

const VIDEO = /\.(mp4|mov|m4v|webm|mkv)$/i;
const AUDIO = /\.(mp3|m4a|aac|wav|ogg|flac)$/i;
const IMAGE = /\.(png|jpe?g|webp|gif)$/i;
export const PROJECT_FILE = /\.toma$/i;

export function kindOf(file: { name: string; type: string }): MediaKind | null {
  if (file.type.startsWith("video/") || VIDEO.test(file.name)) return "video";
  if (file.type.startsWith("audio/") || AUDIO.test(file.name)) return "audio";
  if (file.type.startsWith("image/") || IMAGE.test(file.name)) return "image";
  return null;
}

export function rejectReason(file: { name: string; type: string }): string | null {
  if (PROJECT_FILE.test(file.name)) return "Open one project or choose media files.";
  if (!kindOf(file)) return "Not a supported video, audio or image file.";
  return null;
}

/**
 * Read real duration and size from a local file through the browser's media
 * stack. Rejects when the file can't be decoded so the UI can say so.
 */
export function probeFile(file: File, fps: number, id: string): Promise<MediaAsset> {
  const kind = kindOf(file);
  const url = URL.createObjectURL(file);
  const base = { id, name: file.name, url, status: "ready" as const, addedAt: Date.now() };
  if (kind === "image") {
    return Promise.resolve({ ...base, kind, duration: secondsToFrames(5, fps), hasAudio: false, thumbnailUrl: url });
  }
  return new Promise((resolve, reject) => {
    const el = document.createElement(kind === "audio" ? "audio" : "video");
    el.preload = "metadata";
    el.muted = true;
    const done = () => {
      el.removeAttribute("src");
      el.load();
    };
    el.onloadedmetadata = () => {
      const v = el as HTMLVideoElement;
      if (!Number.isFinite(el.duration) || el.duration <= 0) {
        done();
        reject(new Error("Its length can't be read. Try re-saving it from the app that made it."));
        return;
      }
      const asset: MediaAsset = {
        ...base,
        kind: kind ?? "video",
        duration: Math.max(1, secondsToFrames(el.duration || 0, fps)),
        hasAudio: kind === "audio",
        ...(kind === "video" && v.videoWidth ? { width: v.videoWidth, height: v.videoHeight } : {}),
      };
      done();
      if (kind === "audio") return resolve(asset);
      detectAudio(file).then((hasAudio) => resolve({ ...asset, hasAudio }), () => resolve(asset));
    };
    el.onerror = () => {
      done();
      URL.revokeObjectURL(url);
      reject(new Error("This file couldn't be decoded on this computer."));
    };
    el.src = url;
  });
}

/** Reads `length` bytes at `offset`; fewer at the end of the file. */
export type ByteReader = (offset: number, length: number) => Promise<Uint8Array>;

export const blobReader =
  (blob: Blob): ByteReader =>
  async (offset, length) =>
    new Uint8Array(await blob.slice(offset, offset + length).arrayBuffer());

/**
 * Whether a video file holds a sound stream. Chromium and WebView2 don't
 * expose `audioTracks`, so look for ourselves: MP4/MOV/M4V by their track
 * index (a few small reads, wherever the index sits), anything else by
 * decoding its first 16 MB with WebAudio. No sound stream, or none that
 * decodes, is no sound.
 */
export async function detectAudio(file: Blob): Promise<boolean> {
  const iso = await isoHasAudio(blobReader(file), file.size);
  if (iso !== null) return iso;
  return decodesAudio(file.slice(0, HEAD_BYTES));
}

const HEAD_BYTES = 16 * 1024 * 1024;
/** A track index bigger than this is not a real file's. */
const MAX_INDEX_BYTES = 64 * 1024 * 1024;

const fourcc = (b: Uint8Array, at: number) => String.fromCharCode(b[at]!, b[at + 1]!, b[at + 2]!, b[at + 3]!);
const u32 = (b: Uint8Array, at: number) => ((b[at]! << 24) | (b[at + 1]! << 16) | (b[at + 2]! << 8) | b[at + 3]!) >>> 0;
const TOP_LEVEL = new Set(["ftyp", "moov", "mdat", "free", "skip", "wide", "uuid", "pdin", "moof", "mfra", "styp", "sidx", "meta"]);

/**
 * True when an ISO base media file (MP4, MOV, M4V) has a sound track, false
 * when it has none. Null when it isn't one or its index can't be read.
 */
export async function isoHasAudio(read: ByteReader, size: number): Promise<boolean | null> {
  let offset = 0;
  let first = true;
  while (offset + 8 <= size) {
    const head = await read(offset, 16);
    if (head.length < 8) return null;
    let boxSize = u32(head, 0);
    const type = fourcc(head, 4);
    if (first && !TOP_LEVEL.has(type)) return null;
    first = false;
    let headerSize = 8;
    if (boxSize === 1) {
      if (head.length < 16) return null;
      boxSize = u32(head, 8) * 2 ** 32 + u32(head, 12);
      headerSize = 16;
    } else if (boxSize === 0) {
      boxSize = size - offset;
    }
    if (boxSize < headerSize) return null;
    if (type === "moov") {
      const len = boxSize - headerSize;
      if (len > MAX_INDEX_BYTES) return null;
      const moov = await read(offset + headerSize, len);
      return moovHasSound(moov);
    }
    offset += boxSize;
  }
  return null;
}

/** Walks moov > trak > mdia > hdlr for a "soun" handler. */
function moovHasSound(moov: Uint8Array): boolean {
  const children = (b: Uint8Array, from: number, to: number) => {
    const out: { type: string; start: number; end: number }[] = [];
    let at = from;
    while (at + 8 <= to) {
      let size = u32(b, at);
      let header = 8;
      if (size === 1 && at + 16 <= to) {
        size = u32(b, at + 8) * 2 ** 32 + u32(b, at + 12);
        header = 16;
      } else if (size === 0) size = to - at;
      if (size < header || at + size > to) break;
      out.push({ type: fourcc(b, at + 4), start: at + header, end: at + size });
      at += size;
    }
    return out;
  };
  for (const trak of children(moov, 0, moov.length).filter((c) => c.type === "trak")) {
    for (const mdia of children(moov, trak.start, trak.end).filter((c) => c.type === "mdia")) {
      for (const hdlr of children(moov, mdia.start, mdia.end).filter((c) => c.type === "hdlr")) {
        // version+flags (4), pre_defined (4), then handler_type.
        if (hdlr.end - hdlr.start >= 12 && fourcc(moov, hdlr.start + 8) === "soun") return true;
      }
    }
  }
  return false;
}

type AudioCtx = { decodeAudioData(data: ArrayBuffer): Promise<AudioBuffer> };

/** A small offline context; decoding through it resamples to a low rate to save memory. */
export function offlineContext(sampleRate = 8000): AudioCtx | null {
  const Ctor = (globalThis as { OfflineAudioContext?: new (channels: number, length: number, rate: number) => AudioCtx }).OfflineAudioContext;
  return Ctor ? new Ctor(1, 1, sampleRate) : null;
}

/** Whether WebAudio finds a sound stream in these bytes. Unknown without WebAudio: assume sound. */
async function decodesAudio(bytes: Blob): Promise<boolean> {
  const ctx = offlineContext();
  if (!ctx) return true;
  try {
    const buf = await ctx.decodeAudioData(await bytes.arrayBuffer());
    return buf.length > 0;
  } catch {
    return false;
  }
}
