import { useSyncExternalStore } from "react";

/* Whether the person wants the live preview: on unless they turned it off (Settings > General). Kept on this computer. */

const KEY = "tomada.livePreview";
const listeners = new Set<() => void>();
let on: boolean | null = null;

export function livePreviewOn(): boolean {
  if (on === null) {
    try {
      on = localStorage.getItem(KEY) !== "off";
    } catch {
      on = true;
    }
  }
  return on;
}

/** Counts at once: the viewer takes it up or puts it away while it shows. */
export function setLivePreview(now: boolean): void {
  on = now;
  try {
    localStorage.setItem(KEY, now ? "on" : "off");
  } catch {
    // No storage: for this run only.
  }
  listeners.forEach((l) => l());
}

export function onLivePreview(changed: () => void): () => void {
  listeners.add(changed);
  return () => void listeners.delete(changed);
}

export const useLivePreviewOn = (): boolean => useSyncExternalStore(onLivePreview, livePreviewOn, livePreviewOn);

/** For tests: read it again, as a new start would. */
export function reloadLivePreview(): void {
  on = null;
}
