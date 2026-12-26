/** `to` as large as what is drawn into it. */
function fit(to: HTMLCanvasElement, width: number, height: number): CanvasRenderingContext2D | null {
  if (to.width !== width || to.height !== height) [to.width, to.height] = [width, height];
  return to.getContext("2d", { alpha: false });
}

/** A live picture just drawn. */
export function copyCanvas(from: HTMLCanvasElement, to: HTMLCanvasElement): void {
  if (from.width && from.height) fit(to, from.width, from.height)?.drawImage(from, 0, 0);
}

const pictured = (el: Element): el is HTMLVideoElement | HTMLImageElement => (el instanceof HTMLVideoElement ? el.readyState >= 2 : el instanceof HTMLImageElement && el.complete && el.naturalWidth > 0);

/**
 * What the viewer draws by itself, without a live picture: its videos and images, lowest first, each where its style
 * puts it in the frame. False when there is nothing to copy. Captions are no part of it: they are laid over.
 */
export function copyLayers(frame: HTMLElement, to: HTMLCanvasElement): boolean {
  const [w, h] = [frame.clientWidth, frame.clientHeight].map((v) => Math.round(v * devicePixelRatio)) as [number, number];
  const layers = [...frame.querySelectorAll("video, img")]
    .filter(pictured)
    .map((el) => ({ el, css: getComputedStyle(el) }))
    .filter(({ el, css }) => css.visibility !== "hidden" && css.display !== "none" && Number(css.opacity) > 0 && el.offsetWidth > 0)
    .sort((a, b) => (Number(a.css.zIndex) || 0) - (Number(b.css.zIndex) || 0));
  const g = w && h && layers.length ? fit(to, w, h) : null;
  if (!g) return false;
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.fillStyle = "#000";
  g.fillRect(0, 0, w, h);
  for (const { el, css } of layers) {
    const [x, y, ew, eh] = [el.offsetLeft, el.offsetTop, el.offsetWidth, el.offsetHeight];
    g.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, (x + ew / 2) * devicePixelRatio, (y + eh / 2) * devicePixelRatio);
    if (css.transform !== "none") g.transform(...(new DOMMatrix(css.transform).toFloat64Array().filter((_, i) => [0, 1, 4, 5, 12, 13].includes(i)) as unknown as [number, number, number, number, number, number]));
    g.globalAlpha = Number(css.opacity);
    g.filter = css.filter;
    const [iw, ih] = el instanceof HTMLVideoElement ? [el.videoWidth, el.videoHeight] : [el.naturalWidth, el.naturalHeight];
    const fits = css.objectFit === "contain" ? Math.min(ew / iw, eh / ih) : 0;
    const [dw, dh] = fits ? [iw * fits, ih * fits] : [ew, eh];
    g.drawImage(el, -dw / 2, -dh / 2, dw, dh);
  }
  // As it was: a live picture that takes over is drawn on the same canvas.
  g.setTransform(1, 0, 0, 1, 0, 0);
  [g.globalAlpha, g.filter] = [1, "none"];
  return true;
}
