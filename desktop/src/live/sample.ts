/**
 * How a viewer uses the live preview's channel, with a made-up engine in place of the real one: open
 * /live-sample.html on the dev server. Not part of the app.
 */
import { SharedFrames } from "./frames";
import { MadeUpEngine } from "./madeUp";
import { LiveView } from "./view";

const [W, H, FPS, LENGTH] = [960, 540, 30, 600];
const get = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const [play, seek, busy, says] = [get<HTMLButtonElement>("play"), get<HTMLInputElement>("seek"), get<HTMLInputElement>("busy"), get("says")];

// --- What the engine does: draw ahead of the clock, and skip what is already late.
const engine = new MadeUpEngine(W, H);
const picture = new OffscreenCanvas(W, H).getContext("2d", { willReadFrequently: true })!;
let job = { request: 0, next: 0, still: true };

function pixels(frame: number, part: number): Uint8Array {
  const [w, h] = [W / part, H / part];
  picture.setTransform(1 / part, 0, 0, 1 / part, 0, 0);
  picture.fillStyle = `hsl(${(frame * 2) % 360} 45% 30%)`;
  picture.fillRect(0, 0, W, H);
  picture.fillStyle = "#fff";
  picture.fillRect((frame * 8) % W, 0, 6, H);
  picture.font = "600 120px sans-serif";
  picture.fillText(String(frame), 60, H / 2 + 40);
  return new Uint8Array(picture.getImageData(0, 0, w, h).data.buffer);
}

function drawOne() {
  if (job.next >= LENGTH) return;
  if (!job.still) job.next = Math.max(job.next, at);
  // Playing under load it draws at half the size; a still comes small first, then sharp.
  const parts = job.still ? [4, 1] : [busy.checked ? 2 : 1];
  for (const part of parts) {
    const head = { request: job.request, frame: job.next, revision: 1, width: W / part, height: H / part, part, ready: Date.now(), heard: 0 };
    if (!engine.put(head, pixels(job.next, part))) return;
  }
  job = job.still ? { ...job, next: LENGTH } : { ...job, next: job.next + 1 };
}
setInterval(drawOne, 8);

// --- What the page does.
const source = new SharedFrames(engine.memory);
const view = new LiveView(get<HTMLCanvasElement>("picture"), source);
let request = 0;
let at = 0;
let started: number | null = null;
const count = { shown: 0, skipped: 0 };
let last = -1;

/** A new request: the source hears of it first, then the engine. */
function ask(frame: number, still: boolean) {
  at = frame;
  last = -1;
  source.ask(++request, frame);
  job = { request, next: frame, still };
  // The app's clock is the sound's own. This page has none, so it takes the time of day.
  started = still ? null : performance.now() - (frame / FPS) * 1000;
  play.textContent = still ? "Play" : "Pause";
}

function tick() {
  requestAnimationFrame(tick);
  if (started !== null) {
    at = Math.min(LENGTH - 1, Math.floor(((performance.now() - started) / 1000) * FPS));
    source.at(at);
    seek.value = String(at);
    if (at === LENGTH - 1) ask(at, true);
  }
  const f = view.tick();
  if (f) {
    count.shown++;
    if (last >= 0 && f.frame > last) count.skipped += f.frame - last - 1;
    last = f.frame;
  }
  says.textContent = `clock at ${at}, picture ${last}, shown ${count.shown}, skipped ${count.skipped}`;
}

play.onclick = () => ask(at >= LENGTH - 1 ? 0 : at, started !== null);
seek.max = String(LENGTH - 1);
seek.oninput = () => ask(Number(seek.value), true);
ask(0, true);
tick();
