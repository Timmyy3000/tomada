import { useSyncExternalStore } from "react";

export type Entry<T> = { state: "loading" } | { state: "ready"; value: T } | { state: "failed" };

const LOADING: Entry<never> = { state: "loading" };
/** Default longest one key's work may take before it counts as failed, so a hung decode can't block the keys behind it. */
export const WORK_TIMEOUT_MS = 120_000;

/**
 * An in-memory cache of slow per-file work (decoding sound, drawing a poster
 * frame). Work starts on first ask, runs at most `concurrency` at a time so
 * big files don't pile up in memory, and is done once per key per session.
 */
export function asyncCache<T>(work: (key: string) => Promise<T>, concurrency = 1, timeoutFor: (key: string) => number = () => WORK_TIMEOUT_MS) {
  const entries = new Map<string, Entry<T>>();
  const listeners = new Set<() => void>();
  const queue: string[] = [];
  let running = 0;

  const notify = () => listeners.forEach((l) => l());
  const pump = () => {
    while (running < concurrency && queue.length) {
      const key = queue.shift()!;
      running++;
      // Let the caller's render and the import finish first.
      setTimeout(() => {
        let timer: ReturnType<typeof setTimeout> | undefined;
        const late = new Promise<never>((_, reject) => (timer = setTimeout(() => reject(new Error("Timed out")), timeoutFor(key))));
        Promise.race([work(key), late])
          .then(
            (value) => entries.set(key, { state: "ready", value }),
            () => entries.set(key, { state: "failed" }),
          )
          .finally(() => {
            clearTimeout(timer);
            running--;
            notify();
            pump();
          });
      }, 0);
    }
  };

  const get = (key: string): Entry<T> => {
    const hit = entries.get(key);
    if (hit) return hit;
    entries.set(key, LOADING);
    queue.push(key);
    pump();
    return LOADING;
  };

  /** Settles when `key`'s work is done (at once when cached), starting it if needed. Never rejects. */
  const load = (key: string): Promise<Entry<T>> => {
    const now = get(key);
    if (now.state !== "loading") return Promise.resolve(now);
    return new Promise((resolve) => {
      const check = () => {
        const e = entries.get(key);
        if (e && e.state !== "loading") {
          listeners.delete(check);
          resolve(e);
        }
      };
      listeners.add(check);
    });
  };

  const subscribe = (l: () => void) => {
    listeners.add(l);
    return () => listeners.delete(l);
  };

  /** The entry for `key`, starting its work if needed; null key: nothing to do. */
  const use = (key: string | null): Entry<T> | null =>
    useSyncExternalStore(
      subscribe,
      () => (key ? get(key) : null),
      () => (key ? get(key) : null),
    );

  /** For tests. */
  const reset = () => {
    entries.clear();
    queue.length = 0;
    notify();
  };

  /** For tests and the dev conformance page: a finished value, without the work. */
  const prime = (key: string, value: T) => {
    entries.set(key, { state: "ready", value });
    notify();
  };

  return { get, load, peek: (key: string) => entries.get(key), use, subscribe, reset, prime };
}
