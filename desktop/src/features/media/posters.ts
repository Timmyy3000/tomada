import type { MediaAsset } from "../../domain/types";
import { asyncCache } from "./asyncCache";

/** Poster width in px: about 2x the biggest tile, small enough to keep hundreds in memory. */
const WIDTH = 160;
const TIMEOUT_MS = 20_000;

/** Where in the file to take the poster: 10% in, at most 1 s. */
export const posterTime = (duration: number) => (Number.isFinite(duration) && duration > 0 ? Math.min(1, duration * 0.1) : 0);

const crossOrigin = (url: string) => {
  if (url.startsWith("blob:") || url.startsWith("data:")) return false;
  try {
    return new URL(url, location.href).origin !== location.origin;
  } catch {
    return false;
  }
};

/**
 * Draw one frame of a video to a small WebP (JPEG where WebP isn't
 * encodable) and return a blob URL. Rejects when this computer can't decode
 * the file, which for UHD HEVC in WebView2 without the HEVC extension is
 * expected.
 */
function drawPoster(url: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const v = document.createElement("video");
    let settled = false;
    const finish = (err: Error | null, out?: string) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      v.onloadedmetadata = v.onseeked = v.onerror = null;
      v.removeAttribute("src");
      v.load();
      if (err) reject(err);
      else resolve(out!);
    };
    const timer = setTimeout(() => finish(new Error("Timed out")), TIMEOUT_MS);
    v.muted = true;
    // Metadata first; the seek then fetches only what the poster frame needs.
    v.preload = "metadata";
    v.playsInline = true;
    // The asset protocol (http://asset.localhost on Windows) is another origin. Tauri 2 answers it with
    // Access-Control-Allow-Origin set to the window's origin, so a CORS request keeps the canvas readable.
    if (crossOrigin(url)) v.crossOrigin = "anonymous";
    v.onerror = () => finish(new Error("Can't decode"));
    v.onloadedmetadata = () => {
      if (!v.videoWidth || !v.videoHeight) return finish(new Error("No picture"));
      const t = posterTime(v.duration);
      if (t === 0) v.onseeked?.(new Event("seeked"));
      else v.currentTime = t;
    };
    v.onseeked = () => {
      try {
        const c = document.createElement("canvas");
        c.width = WIDTH;
        c.height = Math.max(1, Math.round((WIDTH * v.videoHeight) / v.videoWidth));
        const g = c.getContext("2d");
        if (!g) return finish(new Error("No canvas"));
        g.drawImage(v, 0, 0, c.width, c.height);
        c.toBlob(
          (blob) => (blob ? finish(null, URL.createObjectURL(blob)) : finish(new Error("No image"))),
          "image/webp",
          0.75,
        );
      } catch (e) {
        finish(e instanceof Error ? e : new Error(String(e)));
      }
    };
    v.src = url;
  });
}

const cache = asyncCache(drawPoster, 2);

export type Poster = { state: "audio" } | { state: "loading" } | { state: "failed" } | { state: "ready"; url: string };

/** The URL to draw a poster from, or null when the asset needs none or brings its own. */
export function posterKey(asset: MediaAsset | undefined): string | null {
  if (!asset || asset.kind !== "video" || asset.thumbnailUrl || !asset.url || asset.status !== "ready") return null;
  return asset.url;
}

/** What to show for `asset`'s thumbnail. Starts drawing a poster frame on first ask. */
export function usePoster(asset: MediaAsset | undefined): Poster {
  const e = cache.use(posterKey(asset));
  if (!asset) return { state: "failed" };
  if (asset.kind === "audio") return { state: "audio" };
  if (asset.thumbnailUrl) return { state: "ready", url: asset.thumbnailUrl };
  if (!e) return { state: "failed" };
  return e.state === "ready" ? { state: "ready", url: e.value } : e;
}

/** A poster URL if one exists already; never starts work. For drag images and references. */
export function posterUrl(asset: MediaAsset | undefined): string | undefined {
  if (!asset || asset.kind === "audio") return undefined;
  if (asset.thumbnailUrl) return asset.thumbnailUrl;
  const key = posterKey(asset);
  const e = key ? cache.peek(key) : undefined;
  return e?.state === "ready" ? e.value : undefined;
}

export const posterCache = cache;
