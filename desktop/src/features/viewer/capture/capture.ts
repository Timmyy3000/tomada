// A file of its own on the app origin (never inlined as a data: URL), loaded by audioWorklet.addModule.
import tapUrl from "./pcm-tap.js?url&no-inline";
import { armTap, type Tap } from "./pcmTapHost";
import type { ScheduledRoute } from "../mixer";
import type { SchedulerStats } from "../scheduler";

/*
 * PCM capture for the 0046 gate. Only in a build with VITE_PCM_CAPTURE=1: everything here is reached through a
 * dynamic import behind that compile-time flag, so production has neither the worklet nor these controls.
 *
 * One shot: Arm, then Play to the end of the timeline. The tap sits in series between the unity sum and the
 * monitor (the only audible route), connected before T0 is chosen. A seek, an edit, a pause or a failure discards
 * the capture. At the natural end it waits 100 ms with the context running, stops the tap once, and offers the
 * .tap file and a small trace to save. Nothing is uploaded.
 */

type Status = "idle" | "armed" | "recording" | "saving" | "ready" | "failed";
interface State {
  status: Status;
  message: string;
  capture: Blob | null;
  trace: string | null;
}
let state: State = { status: "idle", message: "", capture: null, trace: null };
const listeners = new Set<() => void>();
const set = (patch: Partial<State>) => {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
};
export const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
export const snapshot = () => state;

let tap: Tap | null = null;
let attached: ScheduledRoute | null = null;

export function arm() {
  if (state.status === "recording") return;
  set({ status: "armed", message: "Armed: press Play and let the timeline play to its end.", capture: null, trace: null });
  // The small trace rides on the playback trace buffer.
  const g = globalThis as { __tomadaTrace?: unknown[] };
  g.__tomadaTrace = [];
}

export const armed = () => state.status === "armed";
export const recording = () => state.status === "recording";

/** Put the tap in the route, before the first window is placed. */
export async function attach(route: ScheduledRoute): Promise<void> {
  if (state.status !== "armed") return;
  try {
    tap = await armTap(route.ctx, tapUrl);
    route.sum.disconnect(route.monitor);
    route.sum.connect(tap.node);
    tap.node.connect(route.monitor);
    attached = route;
    tap.node.onprocessorerror = () => discard("The tap failed while recording. Run it again.");
    set({ status: "recording", message: "Recording…" });
  } catch (e) {
    tap = null;
    set({ status: "failed", message: `Capture blocked: ${(e as Error).message}.` });
  }
}

function restore() {
  if (attached && tap) {
    tap.node.disconnect();
    attached.sum.disconnect(tap.node);
    attached.sum.connect(attached.monitor);
  }
  tap = null;
  attached = null;
}

/** A seek, an edit, a pause or a failure: no capture this time. */
export function discard(why: string) {
  if (state.status !== "recording") return;
  restore();
  set({ status: "failed", message: `Capture discarded: ${why}` });
}

/** The play reached its natural end: wait 100 ms with the context running, then stop the tap once. */
export async function finish(meta: { t0: number; s0: number; stats: SchedulerStats; build: string; pin: unknown }): Promise<void> {
  if (state.status !== "recording" || !tap || !attached) return;
  set({ status: "saving", message: "Finishing…" });
  const rate = attached.ctx.sampleRate;
  await new Promise((r) => setTimeout(r, 120));
  try {
    const blob = await tap.stop({ origin: Math.round(meta.t0 * rate), start: meta.s0, windows: meta.stats.windows, underruns: meta.stats.underruns, fallback: false });
    const trace = JSON.stringify({
      build: meta.build,
      pin: meta.pin,
      underruns: meta.stats.underruns,
      minLeadMs: Math.round(meta.stats.minLead * 1000),
      windows: meta.stats.windows,
      events: (globalThis as { __tomadaTrace?: unknown[] }).__tomadaTrace ?? [],
    }, (_k, v) => (typeof v === "bigint" ? v.toString() : v));
    restore();
    set({ status: "ready", message: `Captured ${Math.round(blob.size / 1024)} KB.`, capture: blob, trace });
  } catch (e) {
    restore();
    set({ status: "failed", message: `Capture discarded: ${(e as Error).message}. Run it again.` });
  }
}

/** Save through the webview's download: the bytes as they are, no re-encoding. */
function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

export function save() {
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  if (state.capture) download(state.capture, `tomada-${stamp}.tap`);
  if (state.trace) download(new Blob([state.trace], { type: "application/json" }), `tomada-${stamp}.trace.json`);
}
