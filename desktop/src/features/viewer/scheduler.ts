import type { PcmWindow, PreviewPin } from "../../adapter/engine/previewAudio";
import { windowSamples } from "../../adapter/engine/previewAudio";
import { trace } from "./trace";

/*
 * Scheduled preview audio (decisions 0046, 0047): one audio clock. Windows of the pinned mix are scheduled back to
 * back on one AudioContext; the picture follows the samples at the speaker. Forward, 1×, on the timeline only.
 *
 * Every start time is arithmetic on an integer sample cursor, never chained from onended or rAF. A window that
 * arrives after its start time is an underrun: what was scheduled plays out to the contiguous boundary, the picture
 * holds there, and the late window starts a new run at that same sample: nothing skipped, no silence invented.
 */

/** The part of an AudioContext the scheduler uses (a fake in tests). */
export interface AudioClock {
  readonly currentTime: number;
  readonly sampleRate: number;
  readonly baseLatency?: number;
  readonly outputLatency?: number;
  getOutputTimestamp?(): AudioTimestamp;
  createBuffer(channels: number, length: number, rate: number): AudioBuffer;
  createBufferSource(): AudioBufferSourceNode;
}

/** Where windows come from: the preview engine, pinned for this play. */
export interface WindowSource {
  window(pin: PreviewPin, a: number, w: number, stateHash?: string): Promise<PcmWindow>;
  /** `keep`: the next window doesn't cancel it. Null when it was cancelled. */
  prewarm?(pin: PreviewPin, a: number, n: number, keep?: boolean): Promise<unknown>;
}

/** Lead from "ready" to the first sample (s): room for the graph to take the first buffer. */
const START_LEAD = 0.04;
/** Windows asked for at once. */
const AHEAD = 2;
/** No window is asked for that starts later than this after the sample sounding (s): enough for one that is slow to come. */
const PLACED_S = 2;
/** Seconds warmed ahead of the playhead while playing; a new warm goes out when less than half is left. */
const WARM_S = 3;

/** A stretch of contiguous sound: sample `s0` sounds at context time `t0`. A new one starts after each underrun. */
interface Run {
  t0: number;
  s0: number;
}

export interface SchedulerStats {
  underruns: number;
  windows: { first: number; end: number; sha256: string; exact: boolean }[];
  /** Least time any window had between arriving and its start (s). */
  minLead: number;
}

/** First sample of frame `f` at frame rate p/q and sample rate R: ceil(f × R × q / p). */
export const sampleOfFrame = (f: number, pin: Pick<PreviewPin, "fps" | "rate">) => {
  const p = Number(pin.fps.n);
  const q = Number(pin.fps.d);
  return Math.ceil((f * pin.rate * q) / p);
};
/** The frame sample `s` is in: floor(s × p / (R × q)). */
export const frameOfSample = (s: number, pin: Pick<PreviewPin, "fps" | "rate">) => Math.floor((s * Number(pin.fps.n)) / (pin.rate * Number(pin.fps.d)));

export class Scheduler {
  /** Bumped by every start and stop: replies for an older play are dropped. */
  private generation = 0;
  private runs: Run[] = [];
  private nodes: AudioBufferSourceNode[] = [];
  /** End of what is scheduled: the next window's first sample. */
  private cursor = 0;
  private fetchAt = 0;
  private inFlight = 0;
  private warmedTo = 0;
  private stateHash: string | undefined;
  private lastSample = -1;
  private pin: PreviewPin | null = null;
  /** Windows that came, by first sample, waiting for their turn (and for the picture, before the first). */
  private ready = new Map<number, PcmWindow>();
  private primed = false;
  stats: SchedulerStats = { underruns: 0, windows: [], minLead: Infinity };

  constructor(
    readonly ctx: AudioClock,
    private readonly output: AudioNode,
    private readonly source: WindowSource,
    /** Called when a window can't be had: playback should stop and say why. */
    public onError: (e: unknown) => void = () => {},
  ) {}

  get playing(): boolean {
    return this.pin !== null;
  }

  /** When the play's first sample sounded (context time) and which it was: a capture's origin. */
  get firstRun(): Readonly<Run> | undefined {
    return this.runs[0];
  }

  /**
   * Start at `frame` of the pinned mix. `primed` settles when the picture is ready to show its first frame; the
   * first window is asked for at once, alongside it.
   */
  start(pin: PreviewPin, frame: number, primed: Promise<unknown> = Promise.resolve()): void {
    this.stop();
    const g = ++this.generation;
    this.pin = pin;
    const s0 = Math.min(sampleOfFrame(frame, pin), pin.total);
    this.runs = [];
    this.cursor = this.fetchAt = s0;
    this.warmedTo = s0;
    this.lastSample = -1;
    this.stateHash = undefined;
    this.stats = { underruns: 0, windows: [], minLead: Infinity };
    this.inFlight = 0;
    this.ready.clear();
    this.primed = false;
    // Window A and the picture prime together; B is asked for right after A.
    this.pump(g);
    void primed.then(() => {
      if (g !== this.generation) return;
      this.primed = true;
      this.drain(g);
    });
  }

  /**
   * Stop now, at one render boundary for every node. Returns the frame of the first sample not heard, for resume;
   * null when nothing had started.
   */
  stop(): number | null {
    this.generation++;
    const pin = this.pin;
    this.pin = null;
    if (!pin) return null;
    const at = Math.ceil(this.ctx.currentTime * this.ctx.sampleRate) / this.ctx.sampleRate;
    for (const n of this.nodes) {
      try {
        n.stop(at);
      } catch {
        /* never started */
      }
      n.disconnect();
    }
    this.nodes = [];
    this.ready.clear();
    const heard = this.sampleAt(at);
    trace("pcmStop", null, { at, sample: heard, underruns: this.stats.underruns });
    return heard === null ? null : frameOfSample(heard, pin);
  }

  /**
   * The sample sounding at context time `time`; null before the first run. Each run is clamped to its own end (where
   * the next run starts, or the end of what is scheduled), so the gap after an underrun holds at the last sample heard.
   */
  private sampleAt(time: number): number | null {
    if (!this.runs.length) return null;
    let i = this.runs.length - 1;
    while (i > 0 && this.runs[i]!.t0 > time) i--;
    const run = this.runs[i]!;
    const end = this.runs[i + 1]?.s0 ?? this.cursor;
    const s = run.s0 + Math.max(0, Math.floor((time - run.t0) * this.ctx.sampleRate));
    return Math.min(s, end);
  }

  /** Context time at the speaker when the frame painted at `paintMs` (performance.now() time) is seen. */
  outputTime(paintMs: number): number {
    const ts = this.ctx.getOutputTimestamp?.();
    if (ts && ts.contextTime !== undefined && ts.performanceTime !== undefined && ts.performanceTime > 0) return ts.contextTime + (paintMs - ts.performanceTime) / 1000;
    // ponytail: no output timestamp: the latencies the context reports, uncalibrated; a loopback calibration goes here.
    return this.ctx.currentTime - (this.ctx.baseLatency ?? 0) - (this.ctx.outputLatency ?? 0) + (paintMs - performance.now()) / 1000;
  }

  /**
   * The frame to show at paint time `paintMs`: the one whose sound is at the speaker then. Held on the first frame
   * until the first sample sounds, held at the end of what is scheduled during an underrun, never backwards.
   * Null when not playing.
   */
  frameAt(paintMs: number): number | null {
    const pin = this.pin;
    if (!pin) return null;
    const first = this.runs[0];
    if (!first) return frameOfSample(this.cursor, pin);
    const s = this.sampleAt(this.outputTime(paintMs)) ?? first.s0;
    this.lastSample = Math.max(this.lastSample, s);
    return frameOfSample(this.lastSample, pin);
  }

  /** Whether this start's first sample is at the speaker by paint time `paintMs`. */
  heard(paintMs: number): boolean {
    const first = this.runs[0];
    return !!first && this.outputTime(paintMs) >= first.t0;
  }

  /**
   * Whether the speaker at paint time `paintMs` is in an underrun's gap: past the end of what was scheduled, before
   * the late window's run starts. The playhead holds there; a picture that played on would run ahead for good.
   */
  stalled(paintMs: number): boolean {
    const pin = this.pin;
    if (!pin || !this.runs.length || this.cursor >= pin.total) return false;
    const time = this.outputTime(paintMs);
    let i = this.runs.length - 1;
    while (i > 0 && this.runs[i]!.t0 > time) i--;
    const run = this.runs[i]!;
    // Before the first sample: heard() holds the pictures.
    if (time < run.t0) return false;
    const end = this.runs[i + 1]?.s0 ?? this.cursor;
    return time >= run.t0 + (end - run.s0) / this.ctx.sampleRate;
  }

  /** Whether everything up to the end of the timeline has been heard. */
  ended(paintMs: number): boolean {
    const pin = this.pin;
    return !!pin && this.cursor >= pin.total && this.runs.length > 0 && (this.sampleAt(this.outputTime(paintMs)) ?? 0) >= pin.total;
  }

  /** Ask for the window at fetchAt; when it comes, it waits in `ready` for its turn. */
  private fetch(g: number): void {
    const pin = this.pin!;
    const a = this.fetchAt;
    const w = windowSamples(pin.rate);
    this.fetchAt = Math.min(a + w, pin.total);
    this.inFlight++;
    const asked = performance.now();
    this.source.window(pin, a, w, this.stateHash).then(
      (win) => {
        if (g !== this.generation) return;
        this.inFlight--;
        this.stateHash ??= win.stateHash;
        trace("pcmWindow", null, { first: win.first, end: win.end, exact: win.exact, ms: Math.round(performance.now() - asked), reused: win.reused, decoded: win.decoded });
        this.ready.set(win.first, win);
        this.drain(g);
      },
      (e) => {
        if (g !== this.generation) return;
        this.stop();
        this.onError(e);
      },
    );
  }

  /** Place every window whose turn has come, in order, then ask for more. */
  private drain(g: number) {
    if (!this.primed) return;
    for (let w = this.ready.get(this.cursor); w && g === this.generation; w = this.ready.get(this.cursor)) {
      this.ready.delete(w.first);
      this.place(w);
    }
    if (g === this.generation) this.pump(g);
  }

  /** Schedule a window at its place on the clock. */
  private place(w: PcmWindow) {
    const rate = this.ctx.sampleRate;
    let run = this.runs.at(-1);
    const due = run ? run.t0 + (w.first - run.s0) / rate : 0;
    const now = this.ctx.currentTime;
    if (!run || due < now) {
      // First window, or one that came after its time: a new run starts at this very sample.
      if (run) {
        this.stats.underruns++;
        trace("underrun", null, { sample: w.first, late: Math.round((now - due) * 1000) });
      }
      run = { t0: Math.ceil((now + START_LEAD) * rate) / rate, s0: w.first };
      this.runs.push(run);
    }
    const at = run.t0 + (w.first - run.s0) / rate;
    this.stats.minLead = Math.min(this.stats.minLead, at - now);
    const buffer = this.ctx.createBuffer(2, w.end - w.first, rate);
    buffer.copyToChannel(w.left as Float32Array<ArrayBuffer>, 0);
    buffer.copyToChannel(w.right as Float32Array<ArrayBuffer>, 1);
    const node = this.ctx.createBufferSource();
    node.buffer = buffer;
    node.connect(this.output);
    node.start(at);
    // Played out: drop it (a stop() before then stops it with the rest), and there is room for one more.
    const g = this.generation;
    node.onended = () => {
      const i = this.nodes.indexOf(node);
      if (i >= 0) this.nodes.splice(i, 1);
      node.disconnect();
      if (g === this.generation) this.pump(g);
    };
    this.nodes.push(node);
    this.cursor = w.end;
    this.stats.windows.push({ first: w.first, end: w.end, sha256: w.sha256, exact: w.exact });
    trace("pcmSchedule", null, { first: w.first, end: w.end, at, lead: Math.round((at - now) * 1000) });
  }

  /**
   * Keep AHEAD windows asked for, each placed when it comes, up to PLACED_S past the sample sounding; warm the seconds
   * after them. Called when a window comes and when one has played out.
   */
  private pump(g: number) {
    const pin = this.pin!;
    const until = Math.min(pin.total, (this.sampleAt(this.ctx.currentTime) ?? this.cursor) + PLACED_S * pin.rate);
    while (this.inFlight + this.ready.size < AHEAD && this.fetchAt < until) this.fetch(g);
    const warmFrom = Math.max(this.warmedTo, this.fetchAt);
    if (this.source.prewarm && warmFrom < pin.total && warmFrom - this.cursor < (WARM_S / 2) * pin.rate) {
      const n = WARM_S * pin.rate;
      const to = (this.warmedTo = warmFrom + n);
      // Not warmed (cancelled or failed): try again after the next window, unless a later warm already went out.
      const retry = () => {
        if (g === this.generation && this.warmedTo === to) this.warmedTo = warmFrom;
      };
      void this.source.prewarm(pin, warmFrom, n, true).then((r) => r === null && retry(), retry);
    }
  }
}
