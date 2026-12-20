import { useEffect, useState } from "react";
import { DEMO_MEDIA_DIR } from "../../adapter/fixtures";

/**
 * The packaged app serves bundled files (http://tauri.localhost/demo/…, tauri://localhost/demo/…)
 * without Range support: every request gets the whole file with 200 and no Accept-Ranges.
 * WebView2 then reports an empty seekable range and ignores currentTime, so playback starts
 * at 0 whatever the playhead says. Bundled demo media is small (a few MB), so in the packaged
 * app we fetch it once into a Blob and play an object URL, which seeks normally.
 *
 * Project media in engine mode goes through Tauri's asset protocol (convertFileSrc), which
 * answers Range requests, so it is left alone.
 */

const MEDIA = /\.(mp4|m4a|mov|webm|wav)$/i;
/** Keep an unused object URL this long, so a cut back to the same file doesn't refetch it. */
const RELEASE_DELAY_MS = 30_000;

interface Entry {
  promise: Promise<string>;
  objectUrl?: string | undefined;
  refs: number;
  timer?: ReturnType<typeof setTimeout> | undefined;
}

const cache = new Map<string, Entry>();

export function servedWithoutRanges(): boolean {
  const g = globalThis as { __TAURI_INTERNALS__?: unknown; location?: Location };
  if (g.__TAURI_INTERNALS__ !== undefined) return true;
  const loc = g.location;
  return !!loc && (loc.protocol === "tauri:" || loc.hostname === "tauri.localhost");
}

export function needsBlob(url: string | undefined): url is string {
  return !!url && url.startsWith(`${DEMO_MEDIA_DIR}/`) && MEDIA.test(url) && servedWithoutRanges();
}

function acquire(url: string): Entry {
  let entry = cache.get(url);
  if (!entry) {
    const created: Entry = { refs: 0, promise: Promise.resolve(url) };
    created.promise = fetch(url)
      .then((res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return res.blob();
      })
      .then((blob) => {
        // Released while loading: don't create a URL nobody will revoke.
        if (cache.get(url) !== created) return url;
        created.objectUrl = URL.createObjectURL(blob);
        return created.objectUrl;
      })
      // Fall back to the plain URL: it still plays from the start, and a missing file
      // reaches the element's error handler and shows the usual message.
      .catch(() => url);
    entry = created;
    cache.set(url, entry);
  }
  if (entry.timer) clearTimeout(entry.timer);
  entry.timer = undefined;
  entry.refs++;
  return entry;
}

function release(url: string) {
  const entry = cache.get(url);
  if (!entry) return;
  entry.refs--;
  if (entry.refs > 0) return;
  entry.timer = setTimeout(() => {
    if (entry.refs > 0) return;
    cache.delete(url);
    if (entry.objectUrl) URL.revokeObjectURL(entry.objectUrl);
  }, RELEASE_DELAY_MS);
}

/** Revokes every object URL now (tests, leaving the editor). */
export function releaseAllPlayable() {
  for (const [url, entry] of cache) {
    if (entry.timer) clearTimeout(entry.timer);
    if (entry.objectUrl) URL.revokeObjectURL(entry.objectUrl);
    cache.delete(url);
  }
}

/**
 * The URL to give a media element. Unchanged unless the file is bundled demo media in the
 * packaged app; then undefined until its Blob is ready, so nothing plays from an unseekable source.
 */
export function usePlayableUrl(url: string | undefined): string | undefined {
  const blob = needsBlob(url);
  const [ready, setReady] = useState<{ url: string; playable: string } | null>(null);
  useEffect(() => {
    if (!needsBlob(url)) return;
    let live = true;
    acquire(url).promise.then((playable) => {
      if (live) setReady({ url, playable });
    });
    return () => {
      live = false;
      release(url);
    };
  }, [url]);
  if (!blob) return url;
  // Trust `ready` only while its object URL is still the live one: after a release revoked it
  // (the url went away for longer than the delay), a stale `ready` must not reach an element.
  const live = ready?.url === url && (ready.playable === url || cache.get(url)?.objectUrl === ready.playable);
  return live ? ready.playable : undefined;
}
