import type { Codecs, MediaAsset, MediaKind } from "../domain/types";
import { secondsToFrames } from "../domain/time";
import { codecVerdict, CONVERT_FIX } from "./playability";

const hasCodecs = (c: Codecs) => c.video !== undefined || c.audio !== undefined;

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
        reject(new Error("Its length can’t be read. Try re-saving it from the app that made it."));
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
      sniffTracks(file).then(
        ({ hasAudio, codecs }) => resolve({ ...asset, hasAudio: kind === "audio" || hasAudio, ...(hasCodecs(codecs) ? { codecs } : {}) }),
        () => resolve(asset),
      );
    };
    el.onerror = () => {
      done();
      URL.revokeObjectURL(url);
      // Say which part can't be decoded when the container names it.
      sniffTracks(file)
        .then(({ codecs }) => codecVerdict(codecs, kind ?? "video"), () => null)
        .then((v) => reject(new Error(v ? `${v.reason} ${v.fix}` : `This file couldn’t be decoded on this computer. ${CONVERT_FIX}`)));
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

/** What a container says about its first picture and sound streams. Codec names follow ffprobe ("h264", "hevc", "eac3"). */
export interface Tracks {
  hasAudio: boolean;
  codecs: Codecs;
}

/**
 * Whether a video file holds a sound stream, and its codecs where the
 * container names them. Chromium and WebView2 don't expose `audioTracks`, so
 * look for ourselves: MP4/MOV/M4V by their track index (a few small reads,
 * wherever the index sits), Matroska/WebM by the track list near the start.
 * Otherwise decode the first 16 MB with WebAudio: no sound stream, or none
 * that decodes, is no sound.
 */
export async function sniffTracks(file: Blob): Promise<Tracks> {
  const iso = await isoTracks(blobReader(file), file.size);
  if (iso) return iso;
  const mkv = matroskaTracks(new Uint8Array(await file.slice(0, MKV_HEAD_BYTES).arrayBuffer()));
  if (mkv) return mkv;
  return { hasAudio: await decodesAudio(file.slice(0, HEAD_BYTES)), codecs: {} };
}

export const detectAudio = async (file: Blob): Promise<boolean> => (await sniffTracks(file)).hasAudio;

const HEAD_BYTES = 16 * 1024 * 1024;
/** Matroska puts its track list in the first few hundred KB. */
const MKV_HEAD_BYTES = 2 * 1024 * 1024;
/** A track index bigger than this is not a real file's. */
const MAX_INDEX_BYTES = 64 * 1024 * 1024;

const fourcc = (b: Uint8Array, at: number) => String.fromCharCode(b[at]!, b[at + 1]!, b[at + 2]!, b[at + 3]!);
const u32 = (b: Uint8Array, at: number) => ((b[at]! << 24) | (b[at + 1]! << 16) | (b[at + 2]! << 8) | b[at + 3]!) >>> 0;
const TOP_LEVEL = new Set(["ftyp", "moov", "mdat", "free", "skip", "wide", "uuid", "pdin", "moof", "mfra", "styp", "sidx", "meta"]);

/** True when an ISO base media file has a sound track. Null when it isn't one or its index can't be read. */
export async function isoHasAudio(read: ByteReader, size: number): Promise<boolean | null> {
  return (await isoTracks(read, size))?.hasAudio ?? null;
}

/** Tracks of an ISO base media file (MP4, MOV, M4V), or null when it isn't one or its index can't be read. */
export async function isoTracks(read: ByteReader, size: number): Promise<Tracks | null> {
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
      return moovTracks(await read(offset + headerSize, len));
    }
    offset += boxSize;
  }
  return null;
}

/** Sample entry four-character codes, as ffprobe names the codec. */
const ISO_CODECS: Record<string, string> = {
  avc1: "h264", avc3: "h264", hvc1: "hevc", hev1: "hevc", dvh1: "hevc", dvhe: "hevc", av01: "av1", vp09: "vp9", vp08: "vp8",
  mp4v: "mpeg4", apcn: "prores", apch: "prores", apcs: "prores", apco: "prores", ap4h: "prores", ap4x: "prores",
  mp4a: "aac", "ac-3": "ac3", "ec-3": "eac3", "ac-4": "ac4", Opus: "opus", fLaC: "flac", ".mp3": "mp3", dtsc: "dts", dtsh: "dts", dtsl: "dts",
  alac: "alac", lpcm: "pcm", sowt: "pcm", twos: "pcm", ipcm: "pcm", fpcm: "pcm",
};

/** Walks moov > trak > mdia > hdlr (vide/soun) and minf > stbl > stsd for the first sample entry. */
function moovTracks(moov: Uint8Array): Tracks {
  const children = (from: number, to: number) => {
    const out: { type: string; start: number; end: number }[] = [];
    let at = from;
    while (at + 8 <= to) {
      let size = u32(moov, at);
      let header = 8;
      if (size === 1 && at + 16 <= to) {
        size = u32(moov, at + 8) * 2 ** 32 + u32(moov, at + 12);
        header = 16;
      } else if (size === 0) size = to - at;
      if (size < header || at + size > to) break;
      out.push({ type: fourcc(moov, at + 4), start: at + header, end: at + size });
      at += size;
    }
    return out;
  };
  const child = (box: { start: number; end: number }, type: string) => children(box.start, box.end).find((c) => c.type === type);
  const out: Tracks = { hasAudio: false, codecs: {} };
  for (const trak of children(0, moov.length).filter((c) => c.type === "trak")) {
    const mdia = child(trak, "mdia");
    const hdlr = mdia && child(mdia, "hdlr");
    // version+flags (4), pre_defined (4), then handler_type.
    const handler = hdlr && hdlr.end - hdlr.start >= 12 ? fourcc(moov, hdlr.start + 8) : "";
    if (handler !== "soun" && handler !== "vide") continue;
    if (handler === "soun") out.hasAudio = true;
    const stbl = mdia && child(mdia, "minf");
    const stsd = stbl && child(stbl, "stbl") && child(child(stbl, "stbl")!, "stsd");
    // version+flags (4), entry_count (4), then the first entry: size (4), format (4).
    const format = stsd && stsd.end - stsd.start >= 16 ? fourcc(moov, stsd.start + 12) : "";
    const codec = ISO_CODECS[format] ?? (format ? format.trim().toLowerCase() : undefined);
    const key = handler === "soun" ? "audio" : "video";
    if (codec && !out.codecs[key]) out.codecs[key] = codec;
  }
  return out;
}

/** Matroska CodecID prefixes, as ffprobe names the codec. */
const MKV_CODECS: [string, string][] = [
  ["V_MPEG4/ISO/AVC", "h264"], ["V_MPEGH/ISO/HEVC", "hevc"], ["V_AV1", "av1"], ["V_VP9", "vp9"], ["V_VP8", "vp8"],
  ["V_MPEG4/ISO/", "mpeg4"], ["V_MPEG2", "mpeg2video"], ["V_PRORES", "prores"],
  ["A_AAC", "aac"], ["A_EAC3", "eac3"], ["A_AC3", "ac3"], ["A_DTS", "dts"], ["A_TRUEHD", "truehd"], ["A_OPUS", "opus"],
  ["A_VORBIS", "vorbis"], ["A_FLAC", "flac"], ["A_MPEG/L3", "mp3"], ["A_MPEG/L2", "mp2"], ["A_PCM", "pcm"], ["A_ALAC", "alac"],
];

/**
 * Tracks of a Matroska or WebM file from its first bytes: every CodecID
 * element (ID 0x86, a one-byte size, an ASCII "V_…" or "A_…"). Null when it
 * isn't Matroska or names no picture or sound codec there.
 */
export function matroskaTracks(head: Uint8Array): Tracks | null {
  if (head.length < 4 || u32(head, 0) !== 0x1a45dfa3) return null;
  const out: Tracks = { hasAudio: false, codecs: {} };
  let found = false;
  for (let i = 0; i + 3 < head.length; i++) {
    if (head[i] !== 0x86) continue;
    const size = head[i + 1]! & 0x7f;
    if (!(head[i + 1]! & 0x80) || size < 3 || size > 40 || i + 2 + size > head.length) continue;
    const id = String.fromCharCode(...head.subarray(i + 2, i + 2 + size));
    if (!/^[VA]_[A-Z0-9/_.-]+$/.test(id)) continue;
    found = true;
    const key = id[0] === "A" ? "audio" : "video";
    if (key === "audio") out.hasAudio = true;
    const codec = MKV_CODECS.find(([prefix]) => id.startsWith(prefix))?.[1] ?? id.slice(2).toLowerCase();
    if (!out.codecs[key]) out.codecs[key] = codec;
    i += 1 + size;
  }
  return found ? out : null;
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
