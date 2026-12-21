// Desktop debug build only (VITE_PCM_CAPTURE=1). Connect the returned node in series after the unity PCM sum.
// A port of the orchestrator's pcm-tap-host.mjs: one fixed 48 s buffer, transferred once at Stop.

export interface TapStop {
  /** Absolute context frame of the first scheduled sample: round(T0 × rate). */
  origin: number;
  /** Timeline sample index S0. */
  start: number;
  windows: unknown[];
  underruns: number;
  fallback: boolean;
}

export interface Tap {
  node: AudioWorkletNode;
  stop(meta: TapStop): Promise<Blob>;
}

export async function armTap(ctx: AudioContext, moduleURL: string): Promise<Tap> {
  if (ctx.sampleRate !== 48000) throw Error("The tap fixture requires 48 kHz");
  if (!globalThis.isSecureContext || !ctx.audioWorklet) throw Error("No AudioWorklet here (secure context required)");
  await ctx.audioWorklet.addModule(moduleURL);
  const node = new AudioWorkletNode(ctx, "tomada-pcm-tap", {
    numberOfInputs: 1,
    numberOfOutputs: 1,
    outputChannelCount: [2],
    channelCount: 2,
    channelCountMode: "explicit",
    channelInterpretation: "discrete",
  });
  let stopped = false;
  let failed = false;
  node.onprocessorerror = () => {
    failed = true;
  };
  function stop({ origin, start, windows, underruns, fallback }: TapStop): Promise<Blob> {
    if (failed || stopped) throw Error("Invalid tap state");
    stopped = true;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error("Tap stop timed out")), 3000);
      node.port.onmessage = ({ data: { buffer, first, frames, lost, rate } }) => {
        clearTimeout(timeout);
        if (failed || lost || first < 0) return reject(Error("Invalid tap capture"));
        const meta = { first, frames, lost, rate, origin, start, windows, underruns, fallback };
        resolve(new Blob([JSON.stringify(meta) + "\n", new Uint8Array(buffer, 0, frames * 8)], { type: "application/octet-stream" }));
      };
      node.port.postMessage("stop");
    });
  }
  return { node, stop };
}
