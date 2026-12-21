import { DEFAULT_FRAME, DEFAULT_TEXT } from "../domain/properties";
import type { MediaAsset, Project, Track, TrackRole } from "../domain/types";

/**
 * The populated timeline from design 10D (dark, 1096 × 363): seven rows, a
 * 32 s cut, the playhead at 16 s and the V2 inset selected. Dev-only: used by
 * conformance.html and the timeline visual checks, never by the app.
 * Captions (the CC row) have no data model yet, so that row is absent.
 */
export const FPS = 30;
const s = (sec: number) => Math.round(sec * FPS);

// Flat grey thumbnails: thumbnail pixels are masked in the comparison.
const THUMB = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="78" height="44"><rect width="78" height="44" fill="#6b6f7a"/></svg>')}`;

function media(id: string, name: string, seconds: number, kind: MediaAsset["kind"] = "video"): MediaAsset {
  return {
    id,
    name,
    kind,
    duration: s(seconds),
    hasAudio: kind !== "image",
    status: "ready",
    addedAt: 0,
    // Never fetched: the page primes the waveform peaks under this key (see main.tsx).
    url: `conformance:${id}`,
    ...(kind === "video" ? { thumbnailUrl: THUMB, width: 1920, height: 1080 } : {}),
  };
}

const track = (id: string, ref: string, role: TrackRole): Track => ({ id, ref, role, initialRole: role, hidden: false, muted: false, locked: false, soloed: false, color: null });

export const SELECTED = ["c-product"];
export const PLAYHEAD = s(16);

export function conformanceProject(): Project {
  return {
    id: "p-10d",
    name: "Timeline 10D",
    path: "",
    modifiedAt: 0,
    folders: [],
    media: [
      media("m-street", "street.mov", 20),
      media("m-interview", "interview-b.mp4", 60),
      media("m-product", "product.mp4", 20),
      media("m-beach", "beach-01.mov", 20),
      media("m-music", "music-bed.mp3", 60, "audio"),
      media("m-whoosh", "whoosh.wav", 3, "audio"),
    ],
    sequence: {
      fps: FPS,
      frame: { ...DEFAULT_FRAME },
      tracks: [
        track("t-v3", "V3", "title"),
        track("t-v2", "V2", "overlay"),
        track("t-v1", "V1", "video"),
        track("t-a1", "A1", "audio"),
        track("t-a2", "A2", "music"),
        track("t-a3", "A3", "effects"),
      ],
      clips: [
        {
          id: "c-title",
          trackId: "t-v3",
          assetId: "",
          start: s(14),
          sourceIn: 0,
          duration: s(6),
          text: { ...DEFAULT_TEXT, words: "First walkthrough" },
          keyframes: [{ property: "opacity", keys: [{ at: s(0.5), value: 0, ease: "linear" }, { at: s(1.4), value: 100, ease: "linear" }] }],
        },
        { id: "c-product", trackId: "t-v2", assetId: "m-product", start: s(12), sourceIn: 0, duration: s(8) },
        { id: "c-street", trackId: "t-v1", assetId: "m-street", start: 0, sourceIn: 0, duration: s(8) },
        { id: "c-interview", trackId: "t-v1", assetId: "m-interview", start: s(8), sourceIn: 0, duration: s(18), linkId: "l-int" },
        { id: "c-beach", trackId: "t-v1", assetId: "m-beach", start: s(26), sourceIn: 0, duration: s(6) },
        { id: "c-interview-a", trackId: "t-a1", assetId: "m-interview", start: s(8), sourceIn: 0, duration: s(18), linkId: "l-int" },
        { id: "c-music", trackId: "t-a2", assetId: "m-music", start: 0, sourceIn: 0, duration: s(32) },
        { id: "c-whoosh", trackId: "t-a3", assetId: "m-whoosh", start: s(11.5), sourceIn: 0, duration: s(1.5) },
      ],
    },
  };
}
