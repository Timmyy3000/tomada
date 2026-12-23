import { useSyncExternalStore } from "react";
import type { Codecs, MediaAsset, MediaKind } from "../domain/types";

/**
 * Whether this computer's media stack (WebView2, Chromium) can preview a file,
 * in one place so an engine call (a proxy, or engine-rendered preview) can
 * replace it later. Three kinds of evidence, strongest last:
 *  1. up front, the codecs the container or engine names, through canPlayType;
 *  2. a media element's error or a picture with no size;
 *  3. playback that runs without decoding (a black picture, silent sound).
 * A verdict is remembered per media item, so it shows before the next play.
 */

export interface Unplayable {
  /** What can't be decoded: the whole file, its picture or only its sound (the picture still plays). */
  part: "file" | "picture" | "sound";
  reason: string;
  fix: string;
}

export const CONVERT_FIX = "Convert it to MP4 (H.264 video, AAC sound) and import that.";
/** Whether this run plays video without the graphics card (Settings > General; src-tauri/src/video.rs says so before the page starts). */
export const withoutCard = () => (globalThis as { __TOMADA_WITHOUT_CARD__?: boolean }).__TOMADA_WITHOUT_CARD__ === true;
/** HEVC, and what else only the graphics card decodes, plays again with it. */
const pictureFix = () => (withoutCard() ? "Turn off “Play video without the graphics card” in Settings > General and start Tomada again, or convert it to MP4 (H.264 video, AAC sound) and import that." : CONVERT_FIX);

const NAMES: Record<string, string> = {
  h264: "H.264", hevc: "HEVC (H.265)", av1: "AV1", vp9: "VP9", vp8: "VP8", mpeg4: "MPEG-4 Part 2", mpeg2video: "MPEG-2", prores: "ProRes", ffv1: "FFV1", dnxhd: "DNxHD", cfhd: "CineForm",
  aac: "AAC", ac3: "AC-3 (Dolby Digital)", eac3: "E-AC-3 (Dolby Digital Plus)", ac4: "AC-4", dts: "DTS", truehd: "Dolby TrueHD",
  opus: "Opus", vorbis: "Vorbis", flac: "FLAC", mp3: "MP3", mp2: "MP2", pcm: "PCM", alac: "ALAC",
};
export const codecName = (c: string) => NAMES[c] ?? c.toUpperCase();

/** A representative type string per codec, in a container Chromium plays. No entry: never playable here. */
const VIDEO_TYPES: Record<string, string | null> = {
  h264: 'video/mp4; codecs="avc1.640028"',
  hevc: 'video/mp4; codecs="hvc1.1.6.L120.90"',
  av1: 'video/mp4; codecs="av01.0.08M.08"',
  vp9: 'video/webm; codecs="vp9"',
  vp8: 'video/webm; codecs="vp8"',
  mpeg4: 'video/mp4; codecs="mp4v.20.9"',
  mpeg2video: null,
  prores: null,
  ffv1: null,
  dnxhd: null,
  cfhd: null,
};
const AUDIO_TYPES: Record<string, string | null> = {
  aac: 'audio/mp4; codecs="mp4a.40.2"',
  mp3: "audio/mpeg",
  opus: 'audio/webm; codecs="opus"',
  vorbis: 'audio/webm; codecs="vorbis"',
  flac: "audio/flac",
  pcm: "audio/wav",
  ac3: 'audio/mp4; codecs="ac-3"',
  eac3: 'audio/mp4; codecs="ec-3"',
  ac4: 'audio/mp4; codecs="ac-4"',
  alac: 'audio/mp4; codecs="alac"',
  dts: null,
  truehd: null,
  mp2: null,
};

export type CanPlay = (type: string) => string;

/** The answer never changes while the app runs, and every clip on the timeline asks on each draw: one element per type, once. */
const answers = new Map<string, string>();
const browserCanPlay: CanPlay = (type) => {
  if (typeof document === "undefined") return "maybe";
  let answer = answers.get(type);
  if (answer === undefined) answers.set(type, (answer = document.createElement("video").canPlayType(type)));
  return answer;
};

/** 1. Up front: a named codec this computer says it can't play. Unknown codecs aren't judged. */
export function codecVerdict(codecs: Codecs | undefined, kind: MediaKind, canPlay: CanPlay = browserCanPlay): Unplayable | null {
  if (!codecs) return null;
  const judge = (codec: string | undefined, types: Record<string, string | null>) => {
    if (!codec || !(codec in types)) return true;
    const type = types[codec];
    return type ? canPlay(type) !== "" : false;
  };
  const picture = kind === "video" ? judge(codecs.video, VIDEO_TYPES) : true;
  const sound = judge(codecs.audio, AUDIO_TYPES);
  // What never plays here is not the graphics card's doing.
  const fix = codecs.video && VIDEO_TYPES[codecs.video] ? pictureFix() : CONVERT_FIX;
  if (!picture && !sound) {
    return { part: "file", reason: `Its ${codecName(codecs.video!)} video and ${codecName(codecs.audio!)} sound can’t be decoded on this computer.`, fix };
  }
  if (!picture) return { part: "picture", reason: `Its ${codecName(codecs.video!)} video can’t be decoded on this computer.`, fix };
  if (!sound) return { part: "sound", reason: `Its ${codecName(codecs.audio!)} sound can’t be played on this computer. The picture plays without it.`, fix: CONVERT_FIX };
  return null;
}

const MEDIA_ERR_DECODE = 3;
export const MEDIA_ERR_SRC_NOT_SUPPORTED = 4;

/**
 * Whether a file can be read at all: one byte by Range. WebView2 reports a file it
 * can't open (moved, locked, outside the allowed folders) with the same code 4 as
 * one it can't decode, so code 4 is only a decode finding when this is true.
 */
export async function reachable(url: string): Promise<boolean> {
  try {
    const res = await fetch(url, { headers: { Range: "bytes=0-0" } });
    void res.body?.cancel();
    return res.ok;
  } catch {
    return false;
  }
}

/** 2a. A media element's error. Network and abort errors aren't about decoding: null. */
export function errorVerdict(code: number | undefined, element: "picture" | "sound"): Unplayable | null {
  if (code !== MEDIA_ERR_DECODE && code !== MEDIA_ERR_SRC_NOT_SUPPORTED) return null;
  if (element === "sound") return { part: "sound", reason: "Its sound can’t be decoded on this computer.", fix: CONVERT_FIX };
  return {
    part: "file",
    reason: code === MEDIA_ERR_DECODE ? "This file stopped decoding: this computer can’t read part of it." : "This computer can’t decode this file.",
    fix: pictureFix(),
  };
}

/** 2b. Metadata loaded but no picture size, on a file that has picture. */
export function metadataVerdict(el: { videoWidth: number; videoHeight: number }, asset: MediaAsset): Unplayable | null {
  if (asset.kind !== "video" || (el.videoWidth > 0 && el.videoHeight > 0)) return null;
  return { part: "picture", reason: "Its video can’t be decoded on this computer.", fix: pictureFix() };
}

/** What a watch of a playing element saw. Decoded byte counts are Chromium's; undefined elsewhere. */
export interface PlaySample {
  /** Seconds the element was asked to play. */
  played: number;
  /** How far its clock moved in that time. */
  advanced: number;
  videoBytes?: number | undefined;
  audioBytes?: number | undefined;
}

/** Ask to play this long before judging: a slow start isn't a failure. */
export const WATCH_SECONDS = 3;

/** 3. Playback that runs without decoding. `element` is the picture's <video> or a sound clip's <audio>. */
export function playVerdict(s: PlaySample, element: "picture" | "sound", asset: MediaAsset): Unplayable | null {
  if (s.played < WATCH_SECONDS) return null;
  if (s.advanced < 0.1) {
    return element === "sound"
      ? { part: "sound", reason: "Its sound doesn’t play on this computer.", fix: CONVERT_FIX }
      : { part: "file", reason: "This file doesn’t play on this computer.", fix: pictureFix() };
  }
  if (element === "picture" && asset.kind === "video" && s.videoBytes === 0) {
    return { part: "picture", reason: "Its video doesn’t decode on this computer: the picture stays black.", fix: pictureFix() };
  }
  if (asset.hasAudio && s.audioBytes === 0) {
    return { part: "sound", reason: "Its sound doesn’t decode on this computer.", fix: CONVERT_FIX };
  }
  return null;
}

/* -------------------------------------------------------------- memory */

const STORAGE_KEY = "tomada.unplayable.v2";

/**
 * Findings hold for this media stack only: a WebView2 or Chromium update can add a
 * decoder, and playing without the graphics card takes some away, so remembered findings from another one are dropped.
 */
export const mediaStackVersion = () => (typeof navigator === "undefined" ? "" : (navigator.userAgent.match(/(?:Chrome|Edg)\/[\d.]+/g) ?? []).join(" ") + (withoutCard() ? " without the graphics card" : ""));
const reported = new Map<string, Unplayable>();
const listeners = new Set<() => void>();
let loaded = false;

function load() {
  if (loaded) return;
  loaded = true;
  try {
    localStorage.removeItem("tomada.unplayable.v1");
    const raw = localStorage.getItem(STORAGE_KEY);
    const saved = raw ? (JSON.parse(raw) as { stack?: string; items?: Record<string, Unplayable> }) : null;
    if (saved?.stack !== mediaStackVersion()) return;
    for (const [k, v] of Object.entries(saved.items ?? {})) reported.set(k, v);
  } catch {
    /* no storage: remember for this session only */
  }
}

/**
 * Only engine media is remembered across sessions: its id is the file's
 * SHA-256, so the finding stays true. Demo imports are object URLs that die
 * with the session, and a demo finding must not stick to bundled media.
 */
const lasting = (key: string) => /^[0-9a-f]{64}$/i.test(key);

function save() {
  try {
    const items = Object.fromEntries([...reported].filter(([k]) => lasting(k)));
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ stack: mediaStackVersion(), items }));
  } catch {
    /* no storage */
  }
}

/** Remembered per file: the engine's content hash (across sessions), or the asset id in demo mode (this session only). */
const keyOf = (asset: MediaAsset) => asset.id;

const RANK = { sound: 1, picture: 2, file: 3 } as const;

/** Remember what playback found. A worse finding replaces a milder one; a sound and a picture finding make a file one. */
export function reportUnplayable(asset: MediaAsset, v: Unplayable) {
  load();
  const key = keyOf(asset);
  const had = reported.get(key);
  let next = v;
  if (had) {
    if (had.part === v.part || had.part === "file") return;
    if ((had.part === "sound" && v.part === "picture") || (had.part === "picture" && v.part === "sound")) {
      next = { part: "file", reason: "Neither its video nor its sound decodes on this computer.", fix: CONVERT_FIX };
    } else if (RANK[had.part] >= RANK[v.part]) return;
  }
  reported.set(key, next);
  save();
  listeners.forEach((l) => l());
}

/**
 * Playback proved part of the file plays here after all (a codec was installed,
 * or the earlier failure was passing): forget a remembered finding about that
 * part. Only `parts` are cleared: clean sound from the same file says nothing
 * about its picture. The codec check still applies, since it asks this
 * computer afresh every time.
 */
export function clearUnplayable(asset: MediaAsset, parts: readonly Unplayable["part"][]) {
  load();
  const had = reported.get(keyOf(asset));
  if (!had || !parts.includes(had.part)) return;
  reported.delete(keyOf(asset));
  save();
  listeners.forEach((l) => l());
}

/** What's known about previewing `asset` here: a remembered finding, else the codec check. Null: no known problem. */
export function unplayableOf(asset: MediaAsset | undefined, canPlay?: CanPlay): Unplayable | null {
  if (!asset || asset.kind === "image") return null;
  load();
  const seen = reported.get(keyOf(asset));
  const named = codecVerdict(asset.codecs, asset.kind, canPlay);
  // The codec check names the codec, so it says it better when it covers at least as much.
  if (seen && named) return RANK[named.part] >= RANK[seen.part] ? named : seen;
  return seen ?? named;
}

let version = 0;
const subscribe = (l: () => void) => {
  const bump = () => {
    version++;
    l();
  };
  listeners.add(bump);
  return () => listeners.delete(bump);
};

/** Changes with every finding, for what is worked out from several files. */
export const useUnplayableVersion = () =>
  useSyncExternalStore(
    subscribe,
    () => version,
    () => version,
  );

export function useUnplayable(asset: MediaAsset | undefined): Unplayable | null {
  useUnplayableVersion();
  return unplayableOf(asset);
}

/** For tests: read the remembered findings from storage again, as a new session would. */
export function reloadUnplayable() {
  reported.clear();
  loaded = false;
}

/** For tests. */
export function forgetUnplayable() {
  reported.clear();
  loaded = true;
  try {
    localStorage.removeItem(STORAGE_KEY);
  } catch {
    /* no storage */
  }
  listeners.forEach((l) => l());
}
