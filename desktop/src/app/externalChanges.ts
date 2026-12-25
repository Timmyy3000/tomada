/**
 * Notice edits another client (an agent over MCP) makes to the open project.
 *
 * Pushed (engine 0.17 project_watch): `subscribe` calls `notify` when a change arrives, and `sync` runs then.
 * Polled (no watch, or the engine ended it): `sync` runs about once a second while the window is visible.
 * Either way it also runs when the window regains focus or is shown again.
 *
 * Never mid-gesture: while a clip, trim or Media item is being dragged the sync waits. A pushed change that
 * arrives then, or while a sync runs or nobody sees the film, is kept and synced as soon as it can be.
 */
import { usePreview } from "../features/preview/store";
import { filmSeen } from "./clock";

export const EXTERNAL_CHECK_MS = 1000;
/** How soon a pushed change that had to wait is tried again. */
export const EXTERNAL_RETRY_MS = 200;

/** A drag in progress: a timeline gesture or a Media item / file being carried. */
export const dragging = () => document.documentElement.hasAttribute("data-item-dragging") || document.querySelector("[data-dragging]") !== null;

/** Push: call `notify` on each change, `ended` when changes stop arriving. Returns stop. */
export type Subscribe = (notify: () => void, ended: () => void) => () => void;

export function watchExternalChanges(sync: () => Promise<unknown>, busy: () => boolean = dragging, subscribe?: Subscribe): () => void {
  let timer: ReturnType<typeof setInterval> | null = null;
  let retry: ReturnType<typeof setTimeout> | null = null;
  let inFlight = false;
  let pending = false;
  let polling = !subscribe;
  let closed = false;
  const hidden = () => !filmSeen();
  const check = () => {
    if (closed || hidden()) return;
    if (inFlight || busy()) {
      if (pending && !retry) retry = setTimeout(() => ((retry = null), check()), EXTERNAL_RETRY_MS);
      return;
    }
    pending = false;
    inFlight = true;
    void sync().finally(() => {
      inFlight = false;
      if (pending) check(); // arrived during this sync
    });
  };
  const schedule = () => {
    const run = polling && !hidden();
    if (run && !timer) timer = setInterval(check, EXTERNAL_CHECK_MS);
    if (!run && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
  const onVisibility = () => {
    schedule();
    check();
  };
  const unsubscribe = subscribe?.(
    () => {
      pending = true;
      check();
    },
    () => {
      polling = true;
      schedule();
      check();
    },
  );
  schedule();
  document.addEventListener("visibilitychange", onVisibility);
  const small = usePreview.subscribe((now, was) => now.small !== was.small && onVisibility());
  window.addEventListener("focus", check);
  return () => {
    closed = true;
    if (timer) clearInterval(timer);
    if (retry) clearTimeout(retry);
    unsubscribe?.();
    small();
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("focus", check);
  };
}
