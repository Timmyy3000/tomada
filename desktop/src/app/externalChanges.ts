/**
 * Interim: notice edits another client (an agent over MCP) makes to the open
 * project, by checking the engine's head about once a second while the window
 * is visible, and at once when it regains focus. When core ships its
 * project_watch notification, only this module changes: the notification calls
 * `sync` instead of the timer.
 *
 * Never mid-gesture: while a clip, trim or Media item is being dragged the check
 * waits, and the next tick after the drag picks the change up.
 */
export const EXTERNAL_CHECK_MS = 1000;

/** A drag in progress: a timeline gesture or a Media item / file being carried. */
export const dragging = () => document.documentElement.hasAttribute("data-item-dragging") || document.querySelector("[data-dragging]") !== null;

export function watchExternalChanges(sync: () => Promise<unknown>, busy: () => boolean = dragging): () => void {
  let timer: ReturnType<typeof setInterval> | null = null;
  let inFlight = false;
  const check = () => {
    if (inFlight || busy() || document.visibilityState === "hidden") return;
    inFlight = true;
    void sync().finally(() => (inFlight = false));
  };
  const schedule = () => {
    const visible = document.visibilityState !== "hidden";
    if (visible && !timer) timer = setInterval(check, EXTERNAL_CHECK_MS);
    if (!visible && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
  const onVisibility = () => {
    schedule();
    check();
  };
  schedule();
  document.addEventListener("visibilitychange", onVisibility);
  window.addEventListener("focus", check);
  return () => {
    if (timer) clearInterval(timer);
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("focus", check);
  };
}
