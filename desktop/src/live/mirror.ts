/*
 * The film's picture a second time, in the floating preview's window (features/preview). There is one live engine and
 * one viewer: whoever draws hands its canvas over, right after drawing.
 */

const wake = new Set<() => void>();

export const mirror: { /** Takes a picture just drawn. Null while nothing mirrors. */ take: ((from: CanvasImageSource) => void) | null } = { take: null };

/** From here on `take` gets each live picture, and the one on screen at once. Returns stop. */
export function setMirror(take: (from: CanvasImageSource) => void): () => void {
  mirror.take = take;
  wake.forEach((w) => w());
  return () => void (mirror.take === take && (mirror.take = null));
}

/** Called when a mirror comes. Returns stop. */
export function onMirror(came: () => void): () => void {
  wake.add(came);
  return () => void wake.delete(came);
}
