/*
 * Preview levels. Every viewer element routes through its own GainNode into one
 * AudioContext, so a level can go above full (+10 dB dialogue), which
 * `element.volume` (0..1) can't. Without Web Audio (tests, a webview without it)
 * the element's volume is used, capped at full.
 *
 * Each element's sound goes through its track's bus (a meter) into the master
 * (a meter per channel), so the Audio mixer can show what each track and the
 * mix play. The meters read the preview, not the export.
 *
 * Elements are created with crossOrigin="anonymous": Web Audio hears a
 * cross-origin file only when it was fetched with CORS. Tauri's asset protocol
 * answers with Access-Control-Allow-Origin for the window's origin.
 */

let ctx: AudioContext | null | undefined;
let master: GainNode | undefined;
/** One analyser per master channel, left then right. */
let masterMeters: AnalyserNode[] = [];
/** Where the master meters listen (up-mixed to stereo); scheduled sound connects here too, after the master. */
let meterIn: AudioNode | undefined;
const buses = new Map<string, AnalyserNode>();
let routes = new WeakMap<HTMLMediaElement, { node: GainNode; bus: string | undefined }>();

/** Seconds a level takes to settle: short enough for a 1/50 s fade, long enough not to click. */
const SMOOTHING = 0.005;
/** The same for a sound that ends: gone within 10 ms, before the word that was cut out can be heard. */
const END_SMOOTHING = 0.002;
/** Samples a meter reads each time: ~43 ms at 48 kHz, longer than one animation frame. */
const METER_WINDOW = 2048;

/**
 * Diagnosis only (L16): `localStorage["tomada.debug.noMeters"] = "1"`, then reload, plays every sound straight into
 * the master with no meter nodes in the graph, so a Windows run can tell whether the analysers add output latency.
 * The Mixer's meters then read nothing.
 */
const noMeters = () => {
  try {
    return globalThis.localStorage?.getItem("tomada.debug.noMeters") === "1";
  } catch {
    return false;
  }
};

/** The one context. `rate`: the sample rate to create it at (scheduled sound), when it doesn't exist yet. */
function context(rate?: number): AudioContext | null {
  if (ctx !== undefined) return ctx;
  const AC = (globalThis as { AudioContext?: typeof AudioContext }).AudioContext;
  try {
    ctx = AC ? new AC(rate ? { sampleRate: rate, latencyHint: "interactive" } : undefined) : null;
  } catch {
    ctx = null;
  }
  if (ctx) {
    watchOutputs(ctx);
    master = ctx.createGain();
    master.gain.value = masterLevel;
    master.connect(ctx.destination);
    if (noMeters()) return ctx;
    // The splitter takes channels as they are ("discrete"): a mono source would reach L only. Up-mix to stereo
    // first, as the speakers hear it, so mono shows on both meters.
    const stereo = ctx.createGain();
    stereo.channelCount = 2;
    stereo.channelCountMode = "explicit";
    stereo.channelInterpretation = "speakers";
    master.connect(stereo);
    meterIn = stereo;
    const split = ctx.createChannelSplitter(2);
    stereo.connect(split);
    masterMeters = [0, 1].map((ch) => {
      const a = analyser(ctx!);
      split.connect(a, ch);
      return a;
    });
  }
  return ctx;
}

function analyser(c: AudioContext): AnalyserNode {
  const a = c.createAnalyser();
  a.fftSize = METER_WINDOW;
  return a;
}

/** The track's bus: a meter on the way to the master. */
function busFor(c: AudioContext, track: string): AudioNode {
  if (masterMeters.length === 0) return master!; // no meters (diagnosis flag)
  let bus = buses.get(track);
  if (!bus) {
    bus = analyser(c);
    bus.connect(master!);
    buses.set(track, bus);
  }
  return bus;
}

/**
 * Set an element's preview level (linear; 1 is the file as it is), heard on `track`'s meter when given. `endsIn`:
 * seconds until it falls silent, on the sound's own clock, so a page that is late at a cut can't let it run past.
 * Each call replaces the end an earlier one set.
 */
export function setLevel(el: HTMLMediaElement, gain: number, track?: string, endsIn?: number) {
  const c = context();
  if (!c) {
    el.volume = Math.max(0, Math.min(1, gain));
    return;
  }
  let route = routes.get(el);
  if (!route) {
    let source: MediaElementAudioSourceNode;
    try {
      source = c.createMediaElementSource(el);
    } catch {
      // An element joined to a context closed by a device change can't join the new one. The viewer remounts its
      // elements on a change (outputEpoch), so this is only a fallback for one that wasn't.
      el.volume = Math.max(0, Math.min(1, gain));
      return;
    }
    route = { node: c.createGain(), bus: undefined };
    source.connect(route.node);
    route.node.connect(master!);
    routes.set(el, route);
  }
  if (route.bus !== track) {
    // A pooled element plays another track's clip now: move it to that track's meter.
    route.node.disconnect();
    route.node.connect(track ? busFor(c, track) : master!);
    route.bus = track;
  }
  const level = route.node.gain;
  level.cancelScheduledValues(c.currentTime);
  level.setTargetAtTime(gain, c.currentTime, SMOOTHING);
  if (endsIn !== undefined) level.setTargetAtTime(0, c.currentTime + Math.max(0, endsIn), END_SMOOTHING);
}

let masterLevel = 1;
/** The master fader (linear), on the sum of every track, as the engine applies it. The master meters read after it. */
export function setMasterLevel(gain: number) {
  masterLevel = gain;
  if (ctx && master) master.gain.setTargetAtTime(gain, ctx.currentTime, SMOOTHING);
}

/** The page's own players fall silent at context time `when`, where the engine's mix comes in beside them. */
export function pageSilentFrom(when: number) {
  master?.gain.setTargetAtTime(0, when, END_SMOOTHING);
}
/** And are heard again the next time they play: by then they have been paused. */
export function pageHeard() {
  if (!ctx || !master) return;
  master.gain.cancelScheduledValues(ctx.currentTime);
  master.gain.setTargetAtTime(masterLevel, ctx.currentTime, SMOOTHING);
}

/** The context starts suspended until the page has had a gesture; play is one. */
export function resumeMix() {
  if (ctx && ctx.state === "suspended") void ctx.resume().catch(() => {});
}

/** Scheduled preview sound (0046): its route into the one context. */
export interface ScheduledRoute {
  ctx: AudioContext;
  /** Unity, two channels taken as they are: every scheduled window connects here. */
  sum: GainNode;
  /** Local listening (the viewer's mute): after the sum, so a capture tap can sit between them. */
  monitor: GainNode;
}
let route: ScheduledRoute | null = null;
/** Per-track meters read nothing while sound comes mixed from the engine. */
let tracksUnavailable = false;

/**
 * The route for sound the engine mixes, at its sample rate: sum (unity) → monitor → speakers, and the sum to the
 * master meters. The master fader and track levels are already in the samples, so it bypasses them. Null when
 * there's no Web Audio, or the context already runs at another rate: then preview plays through media elements.
 */
export function scheduledRoute(rate: number): ScheduledRoute | null {
  const c = context(rate);
  if (!c || c.sampleRate !== rate) return null;
  if (!route) {
    const sum = c.createGain();
    sum.channelCount = 2;
    sum.channelCountMode = "explicit";
    sum.channelInterpretation = "discrete";
    const monitor = c.createGain();
    sum.connect(monitor);
    monitor.connect(c.destination);
    if (meterIn) sum.connect(meterIn);
    route = { ctx: c, sum, monitor };
  }
  return route;
}

/** The sound begins again at this rate, where it runs at another and has to be the engine's: a clip at another speed. */
export function reopenAt(rate: number) {
  if (ctx && ctx.sampleRate !== rate) reopen("rate");
  context(rate);
}

/** Whether the Mixer's per-track meters can read anything: not while scheduled sound plays. */
export function setTrackMetersUnavailable(v: boolean) {
  tracksUnavailable = v;
}

/** Highest absolute sample in the window, in dBFS; -Infinity for silence. */
export function peakDb(samples: Float32Array): number {
  let peak = 0;
  for (const s of samples) peak = Math.max(peak, Math.abs(s));
  return 20 * Math.log10(peak);
}

const read = (a: AnalyserNode, buf: Float32Array<ArrayBuffer>) => {
  a.getFloatTimeDomainData(buf);
  return peakDb(buf);
};

export interface MeterReading {
  /** Peak dBFS per track id, over the last window. Tracks nothing has played on are absent. */
  tracks: Map<string, number>;
  /** Peak dBFS of the mix, left and right. Empty without Web Audio. */
  master: number[];
  /** Scheduled sound comes mixed: there is nothing per track to read. */
  tracksUnavailable?: true;
}

let scratch: Float32Array<ArrayBuffer> | undefined;

/** What the meters read now. Cheap enough for every animation frame while the mixer shows. */
export function readMeters(): MeterReading {
  if (!ctx) return { tracks: new Map(), master: [] };
  if (tracksUnavailable) {
    scratch ??= new Float32Array(METER_WINDOW);
    return { tracks: new Map(), master: masterMeters.map((a) => read(a, scratch!)), tracksUnavailable: true };
  }
  scratch ??= new Float32Array(METER_WINDOW);
  const tracks = new Map<string, number>();
  for (const [id, a] of buses) tracks.set(id, read(a, scratch));
  return { tracks, master: masterMeters.map((a) => read(a, scratch!)) };
}

/*
 * Output device changes (0046): a context can lose its device (headphones unplugged, another default) and go silent
 * or stall. When the set of outputs really changes, or the context says it was interrupted, the context is closed
 * and the next sound makes a new one on the current device; listeners (scheduled playback) restart from there.
 */
const outputListeners = new Set<() => void>();
let outputsKey: string | undefined;
/** Bumped each time the context is replaced: elements joined to the old one must be made again to be heard. */
let epoch = 0;
export const outputEpoch = () => epoch;
let watching = false;

/** Called after the context was replaced because the output device changed. Returns unsubscribe. */
export function onOutputChange(f: () => void): () => void {
  outputListeners.add(f);
  return () => outputListeners.delete(f);
}

async function readOutputs(): Promise<string> {
  const devices = await globalThis.navigator.mediaDevices.enumerateDevices();
  return devices
    .filter((d) => d.kind === "audiooutput")
    .map((d) => `${d.deviceId}/${d.groupId}`)
    .join("|");
}

function watchOutputs(c: AudioContext) {
  c.addEventListener?.("statechange", () => {
    if (c === ctx && (c.state as string) === "interrupted") reopen("interrupted");
  });
  const media = globalThis.navigator?.mediaDevices;
  if (watching || !media?.addEventListener) return;
  watching = true;
  void readOutputs().then((k) => (outputsKey ??= k), () => {});
  media.addEventListener("devicechange", () => {
    void readOutputs().then((k) => {
      if (k === outputsKey) return; // a camera or microphone, not where sound goes
      outputsKey = k;
      reopen("devicechange");
    }, () => {});
  });
}

/** Close the context and forget its graph; the next sound builds both again. */
function reopen(_why: string) {
  if (!ctx) return;
  const old = ctx;
  ctx = undefined;
  master = undefined;
  masterMeters = [];
  meterIn = undefined;
  buses.clear();
  routes = new WeakMap();
  route = null;
  void old.close().catch(() => {});
  epoch++;
  for (const f of [...outputListeners]) f();
}
