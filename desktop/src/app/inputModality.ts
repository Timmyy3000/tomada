/**
 * Input modality (decision 0040). The focus ring is drawn only while the user is
 * navigating with the keyboard: `<html data-input="keyboard">`. Any pointer press
 * switches back to `pointer`, so a click, drag or touch never leaves a ring behind,
 * even on an element the code focuses afterwards (focus return after closing a menu,
 * collapsing a panel or moving a panel).
 *
 * Only navigation keys switch to keyboard. A shortcut (Space to play, Ctrl+Z, Escape
 * to close a menu opened with the mouse) leaves the modality as it was.
 */
export type InputModality = "pointer" | "keyboard";

const NAVIGATION_KEYS = new Set(["Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"]);

/** Whether this key press is keyboard navigation (Tab, Shift+Tab, arrows, Home/End, Page keys). */
export function isNavigationKey(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey">): boolean {
  return NAVIGATION_KEYS.has(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey;
}

/** Track the modality on `<html data-input>`. Returns a function that stops tracking. */
export function installInputModality(root: HTMLElement = document.documentElement): () => void {
  const win = root.ownerDocument.defaultView ?? window;
  const set = (m: InputModality) => {
    if (root.dataset.input !== m) root.dataset.input = m;
  };
  set("pointer");
  const onPointer = () => set("pointer");
  const onKey = (e: KeyboardEvent) => {
    if (isNavigationKey(e)) set("keyboard");
  };
  // Capture phase, so the attribute changes before any handler moves focus.
  win.addEventListener("pointerdown", onPointer, true);
  win.addEventListener("mousedown", onPointer, true);
  win.addEventListener("keydown", onKey, true);
  return () => {
    win.removeEventListener("pointerdown", onPointer, true);
    win.removeEventListener("mousedown", onPointer, true);
    win.removeEventListener("keydown", onKey, true);
    delete root.dataset.input;
  };
}
