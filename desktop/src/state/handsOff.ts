/** Whether a button is held down anywhere in the window, as in a drag. */
let held = false;
if (typeof window !== "undefined") {
  const note = (e: PointerEvent) => void (held = e.buttons !== 0);
  for (const type of ["pointerdown", "pointerup", "pointercancel", "pointermove"] as const) window.addEventListener(type, note, { capture: true, passive: true });
}

/** Resolves once nothing is being dragged. */
export async function handsOff(): Promise<void> {
  while (held) await new Promise((r) => setTimeout(r, 100));
  // What was let go of just now saves itself first.
  await new Promise((r) => setTimeout(r));
}
