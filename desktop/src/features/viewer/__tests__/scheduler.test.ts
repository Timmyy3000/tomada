import { describe, expect, it } from "vitest";
import type { PcmWindow, PreviewPin } from "../../../adapter/engine/previewAudio";
import { frameOfSample, sampleOfFrame, Scheduler, type AudioClock, type WindowSource } from "../scheduler";

/** A context whose clock the test moves, recording every node it is asked to start. */
class FakeCtx implements AudioClock {
  currentTime = 0;
  outputLatency = 0;
  baseLatency = 0;
  started: { at: number; length: number; first: number; stopped?: number }[] = [];
  /** Those not played out yet: when they end, and what then happens. */
  private sounding: { end: number; over: () => void }[] = [];
  /** The clock goes on to `time`; what has played out by then says so, in order. */
  async play(time: number) {
    for (const n of this.sounding.filter((n) => n.end <= time)) {
      this.currentTime = Math.max(this.currentTime, n.end);
      this.sounding.splice(this.sounding.indexOf(n), 1);
      n.over();
      await flush();
    }
    this.currentTime = Math.max(this.currentTime, time);
  }
  constructor(readonly sampleRate: number) {}
  /** The speaker is at currentTime at performance time P. */
  getOutputTimestamp() {
    return { contextTime: this.currentTime, performanceTime: P };
  }
  createBuffer(_c: number, length: number) {
    const ch: Float32Array[] = [new Float32Array(length), new Float32Array(length)];
    return { length, copyToChannel: (d: Float32Array, i: number) => ch[i]!.set(d), getChannelData: (i: number) => ch[i]! } as unknown as AudioBuffer;
  }
  createBufferSource() {
    const rec: { at: number; length: number; first: number; stopped?: number } = { at: NaN, length: 0, first: NaN };
    const node = {
      buffer: null as AudioBuffer | null,
      onended: null as (() => void) | null,
      connect: () => {},
      disconnect: () => {},
      start: (at: number) => {
        rec.at = at;
        rec.length = node.buffer!.length;
        rec.first = node.buffer!.getChannelData(0)[0]!;
        this.started.push(rec);
        this.sounding.push({ end: at + rec.length / this.sampleRate, over: () => node.onended?.() });
      },
      stop: (at: number) => (rec.stopped = at),
    };
    return node as unknown as AudioBufferSourceNode;
  }
}

/** Windows whose samples carry their own index, answered when the test says. */
class FakeSource implements WindowSource {
  pending: { a: number; w: number; resolve: (w: PcmWindow) => void; reject: (e: unknown) => void }[] = [];
  asked: number[] = [];
  warms: { a: number; keep: boolean | undefined }[] = [];
  /** What the next warm replies: null as if cancelled. */
  warmReply: unknown = {};
  constructor(private readonly pin: PreviewPin) {}
  window(_pin: PreviewPin, a: number, w: number) {
    this.asked.push(a);
    return new Promise<PcmWindow>((resolve, reject) => this.pending.push({ a, w, resolve, reject }));
  }
  async prewarm(_pin: PreviewPin, a: number, _n: number, keep?: boolean) {
    this.warms.push({ a, keep });
    return this.warmReply;
  }
  /** Answer the oldest request. */
  async answer() {
    const p = this.pending.shift()!;
    const end = Math.min(p.a + p.w, this.pin.total);
    // Each sample carries its index, modulo what a float32 holds exactly.
    const left = Float32Array.from({ length: end - p.a }, (_, i) => (p.a + i) % 65536);
    p.resolve({ first: p.a, end, left, right: left, exact: true, sha256: `s${p.a}`, stateHash: "h", reused: 0, decoded: 1 });
    await flush();
  }
}
const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
/** Paint time the fake's output timestamp is taken at. */
const P = 1000;

const pinOf = (rate: number, fps: [bigint, bigint], seconds: number): PreviewPin => ({ project: "p.toma", revision: 1, fps: { n: fps[0], d: fps[1] }, rate, total: Math.ceil(seconds * rate) });
const output = {} as AudioNode;

describe("scheduled preview audio", () => {
  it("maps frames and samples exactly at fractional frame rates", () => {
    const pin = pinOf(48000, [30000n, 1001n], 10);
    expect(sampleOfFrame(1, pin)).toBe(1602); // 1001/30000 s × 48000 = 1601.6, the first sample at or after it
    for (let f = 0; f < 2000; f++) expect(frameOfSample(sampleOfFrame(f, pin), pin)).toBe(f);
  });

  for (const [rate, fps] of [
    [48000, [30000n, 1001n]],
    [44100, [24n, 1n]],
    [44100, [60000n, 1001n]],
  ] as const) {
    // ~2000 windows each: give it room on a busy machine.
    it(`joins every window end to end with no gap or overlap at ${rate} Hz, ${fps[0]}/${fps[1]} fps, to a short last window`, { timeout: 30_000 }, async () => {
      const pin = pinOf(rate, [fps[0], fps[1]], 1000.3); // ~2000 windows
      const ctx = new FakeCtx(rate);
      const src = new FakeSource(pin);
      const s = new Scheduler(ctx, output, src);
      s.start(pin, 31);
      for (let i = 0; i < 5000 && !s.ended(P); i++) {
        while (src.pending.length) await src.answer();
        await ctx.play(ctx.currentTime + 0.25);
      }
      const s0 = sampleOfFrame(31, pin);
      const t0 = ctx.started[0]!.at;
      expect(Number.isInteger(t0 * rate)).toBe(true);
      let next = s0;
      for (const n of ctx.started) {
        expect(n.first).toBe(next % 65536); // the window's first sample is the one after the last
        expect(n.at).toBeCloseTo(t0 + (next - s0) / rate, 9);
        next += n.length;
      }
      expect(next).toBe(pin.total);
      expect(ctx.started.length).toBeGreaterThan(1900);
      expect(s.stats.underruns).toBe(0);
      expect(src.asked.every((a) => a < pin.total)).toBe(true);
    });
  }

  it("holds the first frame until its sound plays, follows the clock, and never goes back", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 90);
    expect(s.frameAt(P)).toBe(90);
    expect(s.heard(P)).toBe(false);
    await src.answer();
    await src.answer();
    const t0 = ctx.started[0]!.at;
    ctx.currentTime = t0 - 0.01;
    expect(s.frameAt(P)).toBe(90);
    // Pictures wait for this: started before the first sample, they ran ahead of the sound by the start latency.
    expect(s.heard(P)).toBe(false);
    ctx.currentTime = t0 + 0.51;
    expect(s.frameAt(P)).toBe(105);
    expect(s.heard(P)).toBe(true);
    expect(s.frameAt(P + 100)).toBe(108); // a later paint shows what sounds then
    ctx.currentTime = t0 + 0.2;
    expect(s.frameAt(P)).toBe(108);
  });

  it("asks for the next window only after the first, and warms the seconds ahead while playing", async () => {
    const pin = pinOf(48000, [30n, 1n], 20);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    expect(src.asked).toEqual([0, 24000]); // A, then B straight after
    await src.answer();
    expect(src.asked).toEqual([0, 24000, 48000]);
    // Warmed from where the asked-for windows end: on open, and on through the play.
    expect(src.warms[0]).toEqual({ a: 48000, keep: true }); // kept: the next window doesn't cancel it
  });

  it("asks for no more than two and a half seconds ahead, and goes on as windows play out", async () => {
    const pin = pinOf(48000, [30n, 1n], 600);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    while (src.pending.length) await src.answer();
    expect(ctx.started).toHaveLength(4); // of 1200: two seconds, all that was asked for
    for (const at of [0.3, 0.6, 1.1, 7.2, 30]) {
      for (let t = ctx.currentTime; t < at; t += 0.1) {
        await ctx.play(Math.min(at, t + 0.1));
        while (src.pending.length) await src.answer();
      }
      const placed = ctx.started.at(-1)!;
      expect(placed.at + placed.length / 48000 - at).toBeGreaterThan(1.4);
      expect(placed.at + placed.length / 48000 - at).toBeLessThanOrEqual(2.55);
    }
    expect(s.stats.underruns).toBe(0);
    // Stopped: what ends then asks for nothing.
    s.stop();
    const asked = src.asked.length;
    await ctx.play(40);
    expect(src.asked).toHaveLength(asked);
  });

  it("asks again for a warm that was cancelled", async () => {
    const pin = pinOf(48000, [30n, 1n], 20);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    src.warmReply = null;
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    src.warmReply = {};
    await flush();
    expect(src.warms.map((w) => w.a)).toEqual([48000, 48000]); // cancelled, so asked again on the next turn
    await src.answer();
    await src.answer();
    expect(src.warms).toHaveLength(2); // warmed: not asked again
  });

  it("on a late window, plays what was scheduled to its end, holds the picture there, then goes on from the next sample", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    await src.answer();
    await src.answer();
    const t0 = ctx.started[0]!.at;
    // The third window comes after its time: 1 s of sound is scheduled, and the clock is at 1.3 s.
    ctx.currentTime = t0 + 1.3;
    expect(s.frameAt(P)).toBe(30); // held at the end of what was scheduled
    await src.answer();
    expect(s.stats.underruns).toBe(1);
    const late = ctx.started[2]!;
    expect(late.first).toBe(48000 % 65536); // nothing skipped
    expect(late.at).toBeGreaterThan(ctx.currentTime);
    // Between the end of what was scheduled and the late window's start: still held at the boundary.
    ctx.currentTime = late.at - 0.01;
    expect(s.frameAt(P)).toBe(30);
    ctx.currentTime = late.at + 0.11;
    expect(s.frameAt(P)).toBe(33);
  });

  it("says when the sound is held in an underrun's gap, and only then", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    expect(s.stalled(P)).toBe(false); // nothing scheduled yet: heard() holds the pictures
    await src.answer();
    await src.answer();
    const t0 = ctx.started[0]!.at;
    ctx.currentTime = t0 - 0.01;
    expect(s.stalled(P)).toBe(false);
    ctx.currentTime = t0 + 0.99;
    expect(s.stalled(P)).toBe(false);
    // 1 s scheduled, the clock at 1.3 s: the gap.
    ctx.currentTime = t0 + 1.3;
    expect(s.stalled(P)).toBe(true);
    await src.answer();
    const late = ctx.started[2]!;
    ctx.currentTime = late.at - 0.01;
    expect(s.stalled(P)).toBe(true); // placed, not yet sounding
    ctx.currentTime = late.at + 0.01;
    expect(s.stalled(P)).toBe(false);
  });

  it("is never stalled once the timeline's last sample is scheduled", async () => {
    const pin = pinOf(48000, [30n, 1n], 0.8);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    await src.answer();
    await src.answer();
    ctx.currentTime = ctx.started[0]!.at + 2;
    expect(s.stalled(P)).toBe(false);
  });

  it("paused in the gap after a late window: resumes from what was heard", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    await src.answer();
    await src.answer();
    ctx.currentTime = ctx.started[0]!.at + 1.3;
    await src.answer();
    expect(s.stats.underruns).toBe(1);
    expect(s.stop()).toBe(30);
  });

  it("drops replies for a play that was stopped, and stops every node at one boundary with the frame to resume from", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 60);
    await src.answer();
    await src.answer();
    ctx.currentTime = ctx.started[0]!.at + 0.25;
    expect(s.stop()).toBe(67); // 2 s + 0.25 s
    expect(new Set(ctx.started.map((n) => n.stopped)).size).toBe(1);
    const before = ctx.started.length;
    while (src.pending.length) await src.answer();
    expect(ctx.started.length).toBe(before);
    expect(s.frameAt(P)).toBeNull();
  });

  it("paused before its first sample: resumes where it started", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 45);
    expect(s.stop()).toBeNull(); // nothing scheduled yet: the playhead stays
    src.pending.splice(0); // that play's requests: their replies are dropped
    s.start(pin, 45);
    await src.answer();
    expect(s.stop()).toBe(45); // scheduled, not yet sounding
  });

  it("waits for the picture before the first window starts", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    let primed!: () => void;
    s.start(pin, 0, new Promise<void>((r) => (primed = r)));
    await src.answer();
    await src.answer();
    expect(ctx.started).toEqual([]);
    ctx.currentTime = 0.2;
    primed();
    await flush();
    expect(ctx.started.map((n) => n.first)).toEqual([0, 24000]);
    expect(ctx.started[0]!.at).toBeGreaterThanOrEqual(0.24);
  });

  it("stops and reports when a window can't be had", async () => {
    const pin = pinOf(48000, [30n, 1n], 10);
    const errors: unknown[] = [];
    const src = new FakeSource(pin);
    const s = new Scheduler(new FakeCtx(48000), output, src, (e) => errors.push(e));
    s.start(pin, 0);
    src.pending.shift()!.reject(new Error("engine stopped"));
    await flush();
    expect(errors).toHaveLength(1);
    expect(s.playing).toBe(false);
  });
});
