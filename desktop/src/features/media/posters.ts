import type { MediaAsset } from "../../domain/types";
import { asyncCache } from "./asyncCache";

/** Poster width in px: about 2x the biggest tile, small enough to keep hundreds in memory. */
const WIDTH = 160;
const TIMEOUT_MS = 20_000;

/** Where to take the poster when the first frame is black: 10% in, at most 1 s. */
export const posterTime = (duration: number) => (Number.isFinite(duration) && duration > 0 ? Math.min(1, duration * 0.1) : 0);

const crossOrigin = (url: string) => {
  if (url.startsWith("blob:") || url.startsWith("data:")) return false;
  try {
    return new URL(url, location.href).origin !== location.origin;
  } catch {
    return false;
  }
};

/** Mean luma (0..255) below this reads as a black or faded-in opening frame. */
const DARK = 16;

/** Mean luma of a small canvas, sampled every 4th pixel. */
export function meanLuma(data: ArrayLike<number>): number {
  let sum = 0;
  let n = 0;
  for (let i = 0; i + 2 < data.length; i += 16) {
    sum += 0.2126 * data[i]! + 0.7152 * data[i + 1]! + 0.0722 * data[i + 2]!;
    n++;
  }
  return n ? sum / n : 0;
}

/**
 * Draw one frame of a video to a small WebP blob URL. Rejects when this
 * computer can't decode the file (HEVC in WebView2 without the extension).
 *
 * The first frame comes free with loading: no seek, one decode (about
 * 0.1 s for 1080p, 0.2 s for 4K here). Seeking to 1 s instead decodes every
 * frame since the previous keyframe (1-3 s for 4K), so only a black or
 * faded-in opening frame is replaced by the frame 10% in, at most 1 s.
 */
function drawPoster(url: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const v = document.createElement("video");
    let settled = false;
    let seeked = false;
    const finish = (err: Error | null, out?: string) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      v.onloadedmetadata = v.onloadeddata = v.onseeked = v.onerror = null;
      v.removeAttribute("src");
      v.load();
      if (err) reject(err);
      else resolve(out!);
    };
    const timer = setTimeout(() => finish(new Error("Timed out")), TIMEOUT_MS);
    v.muted = true;
    v.preload = "auto";
    v.playsInline = true;
    // The asset protocol (http://asset.localhost on Windows) is another origin. Tauri 2 answers it with
    // Access-Control-Allow-Origin set to the window's origin, so a CORS request keeps the canvas readable.
    if (crossOrigin(url)) v.crossOrigin = "anonymous";
    v.onerror = () => finish(new Error("Can’t decode"));
    v.onloadedmetadata = () => {
      if (!v.videoWidth || !v.videoHeight) finish(new Error("No picture"));
    };
    const draw = () => {
      try {
        const c = document.createElement("canvas");
        c.width = WIDTH;
        c.height = Math.max(1, Math.round((WIDTH * v.videoHeight) / v.videoWidth));
        const g = c.getContext("2d", { willReadFrequently: true });
        if (!g) return finish(new Error("No canvas"));
        g.drawImage(v, 0, 0, c.width, c.height);
        const later = posterTime(v.duration);
        if (!seeked && later > 0 && meanLuma(g.getImageData(0, 0, c.width, c.height).data) < DARK) {
          seeked = true;
          v.currentTime = later;
          return;
        }
        c.toBlob((blob) => (blob ? finish(null, URL.createObjectURL(blob)) : finish(new Error("No image"))), "image/webp", 0.75);
      } catch (e) {
        finish(e instanceof Error ? e : new Error(String(e)));
      }
    };
    v.onloadeddata = draw;
    v.onseeked = draw;
    v.src = url;
  });
}

/** An image small enough to keep hundreds of, with its transparency. */
function drawImage(url: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    if (crossOrigin(url)) img.crossOrigin = "anonymous";
    img.onerror = () => reject(new Error("Can’t decode"));
    img.onload = () => {
      try {
        const c = document.createElement("canvas");
        c.width = Math.min(WIDTH, img.naturalWidth);
        c.height = Math.max(1, Math.round((c.width * img.naturalHeight) / img.naturalWidth));
        const g = c.getContext("2d");
        if (!g) return reject(new Error("No canvas"));
        g.imageSmoothingQuality = "high";
        g.drawImage(img, 0, 0, c.width, c.height);
        c.toBlob((blob) => (blob ? resolve(URL.createObjectURL(blob)) : reject(new Error("No image"))), "image/webp", 0.85);
      } catch (e) {
        reject(e instanceof Error ? e : new Error(String(e)));
      }
    };
    img.src = url;
  });
}

/** Marks an image's key: what it is isn't told from its name. */
const IMAGE = "image:";
const draw = (key: string) => (key.startsWith(IMAGE) ? drawImage(key.slice(IMAGE.length)) : drawPoster(key));

/** A poster is one decoded frame: a file that takes longer is stuck, not slow. */
export const POSTER_TIMEOUT_MS = 15_000;
/** A failed poster is tried again on the next ask after this long: a moved file may be back, and a failure is quick. */
export const POSTER_RETRY_MS = 10_000;
const cache = asyncCache(draw, 2, () => POSTER_TIMEOUT_MS, POSTER_RETRY_MS);

export type Poster = { state: "audio" } | { state: "loading" } | { state: "failed" } | { state: "ready"; url: string };

/** The URL to draw a poster from, or null when the asset needs none or brings its own. */
export function posterKey(asset: MediaAsset | undefined): string | null {
  if (!asset || asset.kind === "audio" || asset.thumbnailUrl || !asset.url || asset.status !== "ready") return null;
  return asset.kind === "image" ? IMAGE + asset.url : asset.url;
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
/** A file that failed is there again: its poster is drawn at the next ask. */
export const retryPoster = (url: string) => {
  cache.retry(url);
  cache.retry(IMAGE + url);
};
