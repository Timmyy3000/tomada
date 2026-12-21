import { useSyncExternalStore } from "react";

export type Entry<T> = { state: "loading" } | { state: "ready"; value: T } | { state: "failed"; at?: number };

const LOADING: Entry<never> = { state: "loading" };
/** Default longest one key's work may take before it counts as failed, so a hung decode can't block the keys behind it. */
export const WORK_TIMEOUT_MS = 120_000;

/**
 * An in-memory cache of slow per-file work (decoding sound, drawing a poster
 * frame). Work starts on first ask, runs at most `concurrency` at a time so
 * big files don't pile up in memory, and is done once per key per session.
 * A failure is asked again after `retryAfterMs`, doubling with each failure in a
 * row (a moved file put back, without redoing a file that never works every few
 * seconds), or at once through `retry`; without `retryAfterMs` only `retry` asks again.
 * A `low` ask waits behind every other one (a Media tile behind the timeline), and moves up when asked normally.
 * Low work never takes the last free slot (unless there's only one), so a normal ask can start at once.
 */
export function asyncCache<T>(
  work: (key: string) => Promise<T>,
  concurrency = 1,
  timeoutFor: (key: string) => number = () => WORK_TIMEOUT_MS,
  retryAfterMs?: number,
) {
  const entries = new Map<string, Entry<T>>();
  const listeners = new Set<() => void>();
  const queue: string[] = [];
  const lowQueue: string[] = [];
  /** Failures in a row per key: each one doubles the wait before the next timed ask. */
  const fails = new Map<string, number>();
  let running = 0;

  const notify = () => listeners.forEach((l) => l());
  const pump = () => {
    const lowSlots = Math.max(1, concurrency - 1);
    while ((queue.length && running < concurrency) || (lowQueue.length && running < lowSlots)) {
      const key = queue.shift() ?? lowQueue.shift()!;
      running++;
      // Let the caller's render and the import finish first.
      setTimeout(() => {
        let timer: ReturnType<typeof setTimeout> | undefined;
        const late = new Promise<never>((_, reject) => (timer = setTimeout(() => reject(new Error("Timed out")), timeoutFor(key))));
        Promise.race([work(key), late])
          .then(
            (value) => {
              fails.delete(key);
              entries.set(key, { state: "ready", value });
            },
            () => {
              fails.set(key, (fails.get(key) ?? 0) + 1);
              entries.set(key, retryAfterMs === undefined ? { state: "failed" } : { state: "failed", at: Date.now() });
            },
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

  const get = (key: string, low = false): Entry<T> => {
    const hit = entries.get(key);
    const stale =
      hit?.state === "failed" && retryAfterMs !== undefined && Date.now() - (hit.at ?? 0) >= retryAfterMs * 2 ** ((fails.get(key) ?? 1) - 1);
    if (hit && !stale) {
      const waiting = low ? -1 : lowQueue.indexOf(key);
      if (waiting >= 0) queue.push(...lowQueue.splice(waiting, 1));
      return hit;
    }
    entries.set(key, LOADING);
    (low ? lowQueue : queue).push(key);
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
  const use = (key: string | null, low = false): Entry<T> | null =>
    useSyncExternalStore(
      subscribe,
      () => (key ? get(key, low) : null),
      () => (key ? get(key, low) : null),
    );

  /** Forget a failure for `key`, so the next ask does the work again. Nothing for a value or work in flight. */
  const retry = (key: string | null | undefined) => {
    if (!key || entries.get(key)?.state !== "failed") return;
    entries.delete(key);
    fails.delete(key);
    notify();
  };

  /** For tests. */
  const reset = () => {
    entries.clear();
    fails.clear();
    queue.length = 0;
    lowQueue.length = 0;
    notify();
  };

  /** For tests and the dev conformance page: a finished value, without the work. */
  const prime = (key: string, value: T) => {
    entries.set(key, { state: "ready", value });
    notify();
  };

  return { get, load, peek: (key: string) => entries.get(key), use, subscribe, retry, reset, prime };
}
