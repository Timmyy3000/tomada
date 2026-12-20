/*
 * Preview levels. Every viewer element routes through its own GainNode into one
 * AudioContext, so a level can go above full (+10 dB dialogue), which
 * `element.volume` (0..1) can't. Without Web Audio (tests, a webview without it)
 * the element's volume is used, capped at full.
 *
 * Elements are created with crossOrigin="anonymous": Web Audio hears a
 * cross-origin file only when it was fetched with CORS. Tauri's asset protocol
 * answers with Access-Control-Allow-Origin for the window's origin.
 */

let ctx: AudioContext | null | undefined;
let master: GainNode | undefined;
const routes = new WeakMap<HTMLMediaElement, GainNode>();

/** Seconds a level takes to settle: short enough for a 1/50 s fade, long enough not to click. */
const SMOOTHING = 0.005;

function context(): AudioContext | null {
  if (ctx !== undefined) return ctx;
  const AC = (globalThis as { AudioContext?: typeof AudioContext }).AudioContext;
  try {
    ctx = AC ? new AC() : null;
  } catch {
    ctx = null;
  }
  if (ctx) {
    master = ctx.createGain();
    master.connect(ctx.destination);
  }
  return ctx;
}

/** Set an element's preview level (linear; 1 is the file as it is). */
export function setLevel(el: HTMLMediaElement, gain: number) {
  const c = context();
  if (!c) {
    el.volume = Math.max(0, Math.min(1, gain));
    return;
  }
  let node = routes.get(el);
  if (!node) {
    node = c.createGain();
    c.createMediaElementSource(el).connect(node);
    node.connect(master!);
    routes.set(el, node);
  }
  node.gain.setTargetAtTime(gain, c.currentTime, SMOOTHING);
}

/** The context starts suspended until the page has had a gesture; play is one. */
export function resumeMix() {
  if (ctx && ctx.state === "suspended") void ctx.resume().catch(() => {});
}
