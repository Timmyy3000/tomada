/** Window-level pointer tracking with Escape to cancel. What it returns cancels it too. */
export function track(onMove: (e: PointerEvent) => void, onUp: (e: PointerEvent) => void, onCancel: () => void): () => void {
  const stop = () => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
  };
  const up = (e: PointerEvent) => {
    stop();
    onUp(e);
  };
  const cancel = () => {
    stop();
    onCancel();
  };
  const key = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    cancel();
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", key, true);
  return cancel;
}
