/**
 * Viewer timings for the perf trace, as User Timing measures (`performance.getEntriesByName`):
 *
 * - `viewer.play-start`: play pressed → the first new frame presented by the picture element.
 * - `viewer.cut-gap`: the playhead crosses into a different clip → the incoming clip's frame is
 *   on screen. The outgoing frame stays up meanwhile, so this is how late the cut lands, not black.
 *
 * Decision 0043 budgets play start under 200 ms.
 */

type FrameCallbackVideo = HTMLVideoElement & {
  requestVideoFrameCallback?: (cb: (now: number, meta: { mediaTime: number }) => void) => number;
  cancelVideoFrameCallback?: (id: number) => void;
};

function measure(name: string, start: number, end: number) {
  try {
    performance.measure(name, { start, end });
  } catch {
    /* User Timing unavailable */
  }
}

/** Measures from `start` to the first presented frame whose media time moved on. Returns a cancel. */
export function measurePlayStart(el: HTMLVideoElement, start: number): () => void {
  const v = el as FrameCallbackVideo;
  const from = el.currentTime;
  let id = 0;
  let done = false;
  if (v.requestVideoFrameCallback) {
    const onFrame = (now: number, meta: { mediaTime: number }) => {
      if (done) return;
      if (Math.abs(meta.mediaTime - from) < 1e-3) {
        id = v.requestVideoFrameCallback!(onFrame);
        return;
      }
      done = true;
      measure("viewer.play-start", start, now);
    };
    id = v.requestVideoFrameCallback(onFrame);
    return () => {
      done = true;
      v.cancelVideoFrameCallback?.(id);
    };
  }
  const onTime = () => {
    if (done || Math.abs(el.currentTime - from) < 1e-3) return;
    done = true;
    measure("viewer.play-start", start, performance.now());
  };
  el.addEventListener("timeupdate", onTime);
  return () => {
    done = true;
    el.removeEventListener("timeupdate", onTime);
  };
}

/** Called in the commit where the incoming slot became visible: ends at the next paint. Returns a cancel. */
export function measureCutGap(start: number): () => void {
  let live = true;
  const raf = requestAnimationFrame((now) => {
    if (live) measure("viewer.cut-gap", start, Math.max(now, start));
  });
  return () => {
    live = false;
    cancelAnimationFrame(raf);
  };
}
