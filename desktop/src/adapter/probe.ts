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
        hasAudio: kind === "audio" || hasAudioTrack(v),
        ...(kind === "video" && v.videoWidth ? { width: v.videoWidth, height: v.videoHeight } : {}),
      };
      done();
      resolve(asset);
    };
    el.onerror = () => {
      done();
      URL.revokeObjectURL(url);
      reject(new Error("This file couldn't be decoded on this computer."));
    };
    el.src = url;
  });
}

function hasAudioTrack(v: HTMLVideoElement): boolean {
  const anyV = v as HTMLVideoElement & { mozHasAudio?: boolean; audioTracks?: { length: number } };
  if (typeof anyV.mozHasAudio === "boolean") return anyV.mozHasAudio;
  if (anyV.audioTracks) return anyV.audioTracks.length > 0;
  return true;
}
