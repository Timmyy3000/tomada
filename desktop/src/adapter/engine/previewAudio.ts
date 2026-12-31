import { EngineError, McpClient } from "./mcp";
import type { LineTransport } from "./transport";
import { filmEnd } from "./filmEnd";
import { mul, parseTime, type Rational } from "./time";
import type { EngineTimeline } from "./wire";

/*
 * Scheduled preview audio (decisions 0046, 0047): the engine mixes windows of a pinned revision as raw samples, and
 * the viewer schedules them on one AudioContext clock. Windows come from a preview engine of the app's own (the
 * export engine's spawner: same binary and root, --no-app), so edits, watch and export never wait behind them.
 */

/** What every window of one play is mixed from. Pinned when the play starts; a change starts a new play. */
export interface PreviewPin {
  /** Project path relative to the root, as the engine names it. */
  project: string;
  /** The scene of the film that is heard alone, on its own clock; absent for the film. */
  sequence?: string;
  revision: number;
  /** The timeline's exact frame rate p/q and sample rate R, before the UI rounds anything. */
  fps: Rational;
  rate: number;
  /** N = ceil(exact duration × R): no window starts at or after it. */
  total: number;
  /** Engine audio track numbers to hear; undefined for every track, [] for silence. */
  tracks?: number[];
  /**
   * What the film plays while it shows the scene, on the scene's clock: sample s is the film's sample s + `by`. Outside
   * [from, to) the film doesn't show the scene, and nothing is heard.
   */
  film?: { pin: PreviewPin; by: number; from: number; to: number };
  /** All that decides what is heard, as text: two revisions with the same sound alike. Worked out when asked. */
  sound?: () => string;
}

export interface PcmWindow {
  /** [first, end) in samples at the pinned rate. */
  first: number;
  end: number;
  left: Float32Array;
  right: Float32Array;
  /** False for AAC sound entered from a seek (0047 d1): drawn differently, within loudness tolerance. */
  exact: boolean;
  sha256: string;
  stateHash: string;
  /** Clips read from the engine's decoded cache, and decoded for this window (trace only). */
  reused: number;
  decoded: number;
}

/**
 * Everything of a timeline that its mix is made of. Of a clip and a track that is all but the few fields known to be
 * silent, so what a later engine adds counts until somebody says it doesn't: taken for a change, it is only mixed again.
 */
export function soundOf(timeline: EngineTimeline, hidden: readonly string[] = []): string {
  const silent = (group: string | undefined) => group !== undefined && hidden.some((h) => group === h || group.startsWith(`${h}/`));
  return JSON.stringify([
    timeline.clips.filter((c) => c.stream === "audio").map(({ link: _link, group, ...c }) => [c, silent(group)]),
    (timeline.audio_tracks ?? []).map(({ locked: _locked, ...t }) => t),
    timeline.master_gain_db ?? 0,
  ]);
}

/** The pin of a project as the engine timeline has it at `revision`; `hidden`: the groups whose sound isn't heard, and `layers`, which can end after it. */
export function pinOf(project: string, revision: number, timeline: EngineTimeline, tracks?: number[], hidden?: readonly string[], layers?: unknown): PreviewPin {
  const rate = timeline.audio_rate;
  const { end } = filmEnd(timeline.clips, layers, parseTime(timeline.frame_rate));
  const x = mul(end, { n: BigInt(rate), d: 1n });
  const total = Number((x.n + x.d - 1n) / x.d); // durations are never negative
  return { project, revision, fps: parseTime(timeline.frame_rate), rate, total, sound: () => soundOf(timeline, hidden), ...(tracks ? { tracks } : {}) };
}

/** Window length W: half a second at R (the engine allows up to one). */
export const windowSamples = (rate: number) => Math.round(rate / 2);

interface WindowReply {
  revision?: unknown;
  state_hash?: unknown;
  audio_rate?: unknown;
  first_sample?: unknown;
  end_sample?: unknown;
  audio_sha256?: unknown;
  pcm?: unknown;
  exact?: unknown;
  sources?: { reused?: unknown; decoded?: unknown };
}

const bad = (why: string) => new EngineError("protocol", `The preview engine sent a window that doesn’t fit: ${why}.`);

function base64Bytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes as Uint8Array<ArrayBuffer>));
  return Array.from(d, (b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * Check a render_pcm_window reply against what was asked, then split it into channels. Never logs samples.
 * `stateHash`: the hash the play's first window had; every later one must match.
 */
export async function decodeWindow(body: unknown, pin: PreviewPin, a: number, w: number, stateHash?: string): Promise<PcmWindow> {
  const r = (body ?? {}) as WindowReply;
  if (r.revision !== pin.revision) throw bad(`revision ${String(r.revision)}, not ${pin.revision}`);
  if (typeof r.state_hash !== "string" || (stateHash !== undefined && r.state_hash !== stateHash)) throw bad("the project’s state changed within one play");
  if (r.audio_rate !== pin.rate) throw bad(`rate ${String(r.audio_rate)}, not ${pin.rate}`);
  const end = Math.min(a + w, pin.total);
  if (r.first_sample !== a || r.end_sample !== end) throw bad(`samples ${String(r.first_sample)}..${String(r.end_sample)}, not ${a}..${end}`);
  if (typeof r.exact !== "boolean") throw bad("no exact flag");
  if (typeof r.pcm !== "string" || typeof r.audio_sha256 !== "string") throw bad("no samples");
  const bytes = base64Bytes(r.pcm);
  const frames = end - a;
  if (bytes.length !== frames * 8) throw bad(`${bytes.length} bytes for ${frames} samples`);
  if ((await sha256Hex(bytes)) !== r.audio_sha256) throw bad("the samples don’t match their checksum");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const left = new Float32Array(frames);
  const right = new Float32Array(frames);
  for (let i = 0; i < frames; i++) {
    left[i] = view.getFloat32(i * 8, true);
    right[i] = view.getFloat32(i * 8 + 4, true);
  }
  const count = (v: unknown) => (typeof v === "number" ? v : 0);
  return { first: a, end, left, right, exact: r.exact, sha256: r.audio_sha256, stateHash: r.state_hash, reused: count(r.sources?.reused), decoded: count(r.sources?.decoded) };
}

/** Longest a window or a warm may take before the play gives up on it (ms). */
const CALL_MS = 10_000;

/**
 * The preview engine: opened on first use, kept for the project, closed with it. One request runs at a time (the
 * engine answers in order); a window always cancels the warm in flight, so windows come first.
 */
export class PreviewAudio {
  private ready: Promise<McpClient> | null = null;
  private mcp: McpClient | null = null;
  private warm: AbortController | null = null;
  /** The warm in flight was asked for while playing: windows queue behind it rather than cancel it. */
  private keepWarm = false;
  /** Goes up with each close: a start that began before one must not leave its engine running. */
  private closes = 0;

  constructor(
    private readonly start: () => Promise<LineTransport>,
    private readonly contract: string,
  ) {}

  private client(): Promise<McpClient> {
    const began = this.closes;
    this.ready ??= (async () => {
      const mcp = new McpClient(await this.start(), { clientName: "tomada-desktop-preview", timeoutMs: CALL_MS });
      if (began !== this.closes) {
        mcp.close();
        throw new EngineError("cancelled", "The preview was closed while its engine started.");
      }
      this.mcp = mcp;
      const info = await mcp.initialize();
      if (info.contract !== this.contract) {
        mcp.close();
        throw new EngineError("unsupported", `The preview engine reports contract ${info.contract ?? "none"}, not ${this.contract}.`);
      }
      void mcp.exitedPromise.then(() => {
        if (this.mcp === mcp) this.ready = this.mcp = null; // stopped: the next use starts another
      });
      return mcp;
    })().catch((e) => {
      if (began === this.closes) this.ready = null;
      throw e;
    });
    return this.ready;
  }

  /** Open it now (project open), so the first Play doesn't pay the start. */
  open(): Promise<void> {
    return this.client().then(() => undefined);
  }

  private args(pin: PreviewPin, a: number, n: number) {
    return { project: pin.project, ...(pin.sequence === undefined ? {} : { sequence: pin.sequence }), revision: pin.revision, start_sample: a, n_samples: n, ...(pin.tracks ? { tracks: pin.tracks } : {}) };
  }

  /** Samples [a, min(a + w, N)) of the pinned mix. */
  async window(pin: PreviewPin, a: number, w: number, stateHash?: string, signal?: AbortSignal): Promise<PcmWindow> {
    if (a < 0 || a >= pin.total) throw new EngineError("invalid_request", `No window starts at sample ${a} of ${pin.total}.`);
    if (pin.film) return this.filmWindow(pin, pin.film, a, w, signal);
    if (!this.keepWarm) this.warm?.abort();
    const mcp = await this.client();
    const body = await mcp.callTool("render_pcm_window", this.args(pin, a, w), { ...(signal ? { signal } : {}) });
    return decodeWindow(body, pin, a, w, stateHash);
  }

  /** Which of the film's samples are heard in [a, a + n) of the scene; null for none. */
  private inFilm({ pin, by, from, to }: NonNullable<PreviewPin["film"]>, a: number, n: number): [first: number, n: number] | null {
    const [lo, hi] = [Math.max(a, from, -by), Math.min(a + n, to, pin.total - by)];
    return hi > lo ? [lo + by, hi - lo] : null;
  }

  private async filmWindow(pin: PreviewPin, film: NonNullable<PreviewPin["film"]>, a: number, w: number, signal?: AbortSignal): Promise<PcmWindow> {
    const end = Math.min(a + w, pin.total);
    const [left, right] = [new Float32Array(end - a), new Float32Array(end - a)];
    const there = this.inFilm(film, a, end - a);
    const heard = there && (await this.window(film.pin, ...there, undefined, signal));
    if (heard) {
      left.set(heard.left, heard.first - film.by - a);
      right.set(heard.right, heard.first - film.by - a);
    }
    // Silence has no state of its own to name: the revision, which every window of the film was checked for, stands for both.
    return { first: a, end, left, right, exact: heard?.exact ?? true, sha256: heard?.sha256 ?? "", stateHash: `film ${film.pin.revision}`, reused: heard?.reused ?? 0, decoded: heard?.decoded ?? 0 };
  }

  /**
   * Decode [a, a + n) ahead into the engine's cache (at most 30 s). Replaces the warm before it, and is itself
   * cancelled by the next window (the engine stops at the next clip, and its reply is drained before anything else),
   * unless `keep`: a warm while playing runs, the windows after it wait (it is issued a second or more ahead).
   */
  async prewarm(pin: PreviewPin, a: number, n: number, keep = false): Promise<{ reused: number; decoded: number; ms: number } | null> {
    if (a < 0 || a >= pin.total) return null;
    if (pin.film) {
      const there = this.inFilm(pin.film, a, n);
      return there && this.prewarm(pin.film.pin, ...there, keep);
    }
    this.warm?.abort();
    const ctrl = (this.warm = new AbortController());
    this.keepWarm = keep;
    const t0 = performance.now();
    const end = a + Math.min(n, 30 * pin.rate, pin.total - a);
    let [from, reused, decoded] = [a, 0, 0];
    try {
      const mcp = await this.client();
      for (;;) {
        const r = await mcp.callTool<{ sources?: { reused?: number; decoded?: number }; yielded?: boolean; end_sample?: number }>("audio_prewarm", this.args(pin, from, end - from), {
          signal: ctrl.signal,
          onProgress: () => {}, // carries a progress token, as the engine's cancellable calls expect
        });
        reused += r.sources?.reused ?? 0;
        decoded += r.sources?.decoded ?? 0;
        // From contract 0.34 a warm gives way to a window sent meanwhile and stops at end_sample: the rest goes again,
        // or it would stay cold. Only forward, so a reply that didn't move can't loop.
        if (!r.yielded || typeof r.end_sample !== "number" || r.end_sample <= from || r.end_sample >= end) break;
        from = r.end_sample;
      }
      return { reused, decoded, ms: performance.now() - t0 };
    } catch (e) {
      if (ctrl.signal.aborted) return null;
      throw e;
    } finally {
      if (this.warm === ctrl) {
        this.warm = null;
        this.keepWarm = false;
      }
    }
  }

  close(): void {
    this.closes++;
    this.warm?.abort();
    this.mcp?.close();
    this.ready = this.mcp = null;
  }
}
