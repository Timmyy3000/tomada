/**
 * Playback traces for debugging cuts in a real WebView: off unless `globalThis.__tomadaTrace = []` is set (DevTools).
 * Then every seek, lip-sync rate nudge, seeked, play, playing, first presented frame, deadline miss and standby overflow is pushed there,
 * newest last, keeping the last TRACE_MAX. `el` is named by its clip (data-layer for pictures, data-voice for sounds).
 */
export interface TraceEvent {
  t: number;
  kind:
    | "seek"
    | "nudge"
    | "seeked"
    | "play"
    | "playing"
    | "presented"
    | "deadlineMiss"
    | "standbyOverflow"
    | "pcmWindow"
    | "pictureFailed" | "pcmSchedule" | "pcmChange"
    | "pcmStop"
    | "underrun"
    | "audioClock"
    | "catchUp"
    | "catchUpSkipped"
    | "device";
  el?: string;
  [k: string]: unknown;
}
const TRACE_MAX = 2000;
const buffer = () =>
  (globalThis as { __tomadaTrace?: TraceEvent[] }).__tomadaTrace;
export const tracing = () => Array.isArray(buffer());

export function trace(
  kind: TraceEvent["kind"],
  el?: HTMLMediaElement | null,
  data: Record<string, unknown> = {},
) {
  const b = buffer();
  if (!Array.isArray(b)) return;
  const name = el
    ? (el.dataset.layer ?? el.dataset.voice ?? el.tagName.toLowerCase()) +
      (el.dataset.standby ? " (standby)" : "")
    : undefined;
  b.push({
    t: Math.round(performance.now() * 10) / 10,
    kind,
    ...(name ? { el: name } : {}),
    ...data,
  });
  if (b.length > TRACE_MAX) b.splice(0, b.length - TRACE_MAX);
}
