import { describe, expect, it } from "vitest";
import type { PcmWindow, PreviewPin } from "../../../adapter/engine/previewAudio";
import { frameOfSample, sampleOfFrame, Scheduler, type AudioClock, type WindowSource } from "../scheduler";

/** `rev`: the revision it was mixed from. */
type Started = { at: number; length: number; first: number; rev: number; right: Float32Array; stopped?: number };

/** A context whose clock the test moves, recording every node it is asked to start. */
class FakeCtx implements AudioClock {
  currentTime = 0;
  outputLatency = 0;
  baseLatency = 0;
  started: Started[] = [];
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
    const rec: Started = { at: NaN, length: 0, first: NaN, rev: NaN, right: new Float32Array() };
    const node = {
      buffer: null as AudioBuffer | null,
      onended: null as (() => void) | null,
      connect: () => {},
      disconnect: () => {},
      start: (at: number) => {
        rec.at = at;
        rec.length = node.buffer!.length;
        rec.first = node.buffer!.getChannelData(0)[0]!;
        rec.right = node.buffer!.getChannelData(1);
        rec.rev = rec.right.at(-1)!; // its first few may come out of another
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
  pending: { pin: PreviewPin; a: number; w: number; resolve: (w: PcmWindow) => void; reject: (e: unknown) => void }[] = [];
  asked: number[] = [];
  warms: { a: number; keep: boolean | undefined }[] = [];
  /** What the next warm replies: null as if cancelled. */
  warmReply: unknown = {};
  constructor(_pin?: PreviewPin) {}
  window(pin: PreviewPin, a: number, w: number) {
    this.asked.push(a);
    return new Promise<PcmWindow>((resolve, reject) => this.pending.push({ pin, a, w, resolve, reject }));
  }
  async prewarm(_pin: PreviewPin, a: number, _n: number, keep?: boolean) {
    this.warms.push({ a, keep });
    return this.warmReply;
  }
  /** Answer the oldest request, or the oldest for revision `rev`. */
  async answer(rev?: number) {
    const p = this.pending.splice(rev === undefined ? 0 : this.pending.findIndex((r) => r.pin.revision === rev), 1)[0]!;
    const end = Math.min(p.a + p.w, p.pin.total);
    // Each sample carries its index, modulo what a float32 holds exactly.
    const left = Float32Array.from({ length: end - p.a }, (_, i) => (p.a + i) % 65536);
    p.resolve({ first: p.a, end, left, right: new Float32Array(end - p.a).fill(p.pin.revision), exact: true, sha256: `s${p.a}`, stateHash: `h${p.pin.revision}`, reused: 0, decoded: 1 });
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

  it("goes on by the same clock past the last clip, and starts there without a sound to wait for", async () => {
    const pin = pinOf(48000, [30n, 1n], 0.8);
    const ctx = new FakeCtx(48000);
    const src = new FakeSource(pin);
    const s = new Scheduler(ctx, output, src);
    s.start(pin, 0);
    await src.answer();
    await src.answer();
    const t0 = ctx.started[0]!.at;
    // Titles stand until 3 s: every frame in turn, across the last sample and after it.
    const seen: number[] = [];
    for (let i = 0; i < 90; i++) {
      ctx.currentTime = t0 + i / 30 + 1e-6;
      seen.push(s.frameAt(P)!);
    }
    expect(seen).toEqual(Array.from({ length: 90 }, (_, i) => i));
    expect(s.stop()).toBe(89);
    // Play pressed in that tail: from the same frame, heard at once, nothing asked for.
    const asked = src.asked.length;
    s.start(pin, 60);
    await flush();
    expect([s.frameAt(P), s.heard(P)]).toEqual([60, false]);
    ctx.currentTime += 0.5 + 0.05;
    expect([s.heard(P), s.stalled(P), src.asked.length]).toEqual([true, false, asked]);
    expect(s.frameAt(P)).toBe(75);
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

describe("an edit while the sound plays", () => {
  const RATE = 48000;
  const like = (revision: number, sound: string, seconds = 20): PreviewPin => ({ ...pinOf(RATE, [30n, 1n], seconds), revision, sound: () => sound });
  /** Playing revision 1 from the top, a second and a half in; every request answered. */
  const playing = async (pin = like(1, "a")) => {
    const ctx = new FakeCtx(RATE);
    const src = new FakeSource();
    const errors: unknown[] = [];
    const s = new Scheduler(ctx, output, src, (e) => errors.push(e));
    s.start(pin, 0);
    const go = async (to: number, rev?: number) => {
      while (ctx.currentTime < to) {
        await ctx.play(Math.min(to, ctx.currentTime + 0.05));
        while (src.pending.some((p) => rev === undefined || p.pin.revision === rev)) await src.answer(rev);
      }
    };
    await flush();
    while (src.pending.length) await src.answer();
    const t0 = ctx.started[0]!.at;
    await go(t0 + 1.5);
    return { ctx, src, s, go, t0, errors };
  };
  /** What the speaker gets: [sample, revision, seconds], end to end, each cut where it was stopped. */
  const heard = (ctx: FakeCtx) =>
    ctx.started.map((n) => ({ ...n, end: Math.min(n.at + n.length / RATE, n.stopped ?? Infinity) })).filter((n) => n.end - n.at > 1e-9);
  const seamless = (ctx: FakeCtx, t0: number) => {
    let at = t0;
    for (const n of heard(ctx)) {
      expect(n.at).toBeCloseTo(at, 9);
      expect(n.first).toBe(Math.round((n.at - t0) * RATE) % 65536);
      at = n.end;
    }
    return at;
  };

  it("that changes no sound leaves it alone: nothing asked, nothing stopped", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    const asked = src.asked.length;
    expect(s.change(like(2, "a"))).toBe(false);
    await flush();
    expect(src.asked).toHaveLength(asked);
    await go(t0 + 4);
    expect(new Set(ctx.started.map((n) => n.rev))).toEqual(new Set([1]));
    expect(ctx.started.every((n) => n.stopped === undefined)).toBe(true);
    seamless(ctx, t0);
  });

  it("goes over to the new mix at one sample, with no gap, no overlap and the picture's clock as it was", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    expect(s.change(like(2, "b"))).toBe(true);
    // The old mix goes on for as long as the new one takes.
    const frames: number[] = [];
    const watch = async (to: number, rev?: number) => {
      while (ctx.currentTime < to - 1e-9) {
        await go(Math.min(to, ctx.currentTime + 1 / 30), rev);
        frames.push(s.frameAt(P)!);
        expect(s.heard(P)).toBe(true);
        expect(s.stalled(P)).toBe(false);
      }
    };
    await watch(t0 + 1.8, 1);
    expect(ctx.started.every((n) => n.rev === 1 && n.stopped === undefined)).toBe(true);
    const over = ctx.currentTime;
    await watch(t0 + 6);
    expect(frames.every((f, i) => i === 0 || (f - frames[i - 1]! >= 0 && f - frames[i - 1]! <= 2))).toBe(true);
    expect(seamless(ctx, t0)).toBeGreaterThan(t0 + 6);
    const played = heard(ctx).map((n) => n.rev);
    expect(played).toEqual([...played].sort());
    const first = heard(ctx).find((n) => n.rev === 2)!;
    expect(first.at - over).toBeGreaterThan(0.03);
    expect(first.at - over).toBeLessThan(0.12);
    expect(s.stats.underruns).toBe(0);
    expect(src.pending.every((p) => p.pin.revision === 2)).toBe(true);
  });

  it("fades from the old mix to the new one over 5 ms where they change over, and nowhere else", async () => {
    const { ctx, s, go, t0 } = await playing();
    s.change(like(2, "b"));
    await go(t0 + 4);
    const [first, ...others] = heard(ctx).filter((n) => n.rev === 2);
    // The right channel is the revision: from 1 to 2 in equal steps, with no jump into it or out of it.
    const steps = [1, ...first!.right.slice(0, 240), 2].map((v, i, all) => (i ? v - all[i - 1]! : 0)).slice(1);
    expect(steps).toHaveLength(241);
    for (const d of steps) expect(d).toBeCloseTo(1 / 241, 5);
    expect(first!.right.slice(240).every((v) => v === 2)).toBe(true);
    // Every other window is what the engine sent, to the bit.
    expect(others.length).toBeGreaterThan(3);
    expect(others.every((n) => n.right.every((v) => v === 2))).toBe(true);
    expect(ctx.started.filter((n) => n.rev === 1).every((n) => n.right.every((v) => v === 1))).toBe(true);
  });

  it("whose sound is slow to come is asked for further on, and the old one plays until then", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    s.change(like(2, "b"));
    const first = src.pending.find((p) => p.pin.revision === 2)!.a;
    await go(t0 + 2.5, 1); // both windows would be over
    await src.answer(2);
    await src.answer(2);
    const again = src.pending.filter((p) => p.pin.revision === 2).map((p) => p.a);
    expect(again).toHaveLength(2);
    expect(again[0]!).toBeGreaterThan(first + RATE);
    await go(t0 + 7);
    seamless(ctx, t0);
    // Asked for near the end of what the old one had placed, it still comes out of it, not out of silence.
    expect(heard(ctx).find((n) => n.rev === 2)!.right[0]!).toBeCloseTo(1 + 1 / 241, 5);
    expect(heard(ctx).at(-1)!.rev).toBe(2);
    expect(s.stats.underruns).toBe(0);
  });

  it("and another before it was heard: only the last is made, and an undo of it none", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    s.change(like(2, "b"));
    s.change(like(3, "c"));
    while (src.pending.length) await src.answer();
    await go(t0 + 3);
    expect(new Set(heard(ctx).map((n) => n.rev))).toEqual(new Set([1, 3]));
    s.change(like(4, "d"));
    expect(s.change(like(5, "c"))).toBe(false);
    await go(t0 + 6);
    expect(new Set(heard(ctx).map((n) => n.rev))).toEqual(new Set([1, 3]));
    seamless(ctx, t0);
  });

  it("before anything was heard starts again from the same frame, once the picture is there", async () => {
    const ctx = new FakeCtx(RATE);
    const src = new FakeSource();
    const s = new Scheduler(ctx, output, src);
    let primed!: () => void;
    s.start(like(1, "a"), 45, new Promise<void>((r) => (primed = r)));
    expect(s.change(like(2, "b"))).toBe(true);
    while (src.pending.length) await src.answer();
    expect(ctx.started).toEqual([]);
    primed();
    await flush();
    expect(ctx.started[0]).toMatchObject({ rev: 2, first: 72000 % 65536 });
    expect(ctx.started.every((n) => n.rev === 2)).toBe(true);
  });

  it("and another within its last 40 ms: what the first one ended stays ended, and never two mixes at once", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    s.change(like(2, "b"));
    while (src.pending.length) await src.answer();
    // The first change is 20 ms from the speaker still.
    ctx.currentTime += 0.02;
    s.change(like(3, "c"));
    while (src.pending.length) await src.answer();
    await go(t0 + 4);
    const all = heard(ctx).sort((a, b) => a.at - b.at);
    for (let i = 1; i < all.length; i++) expect(all[i]!.at).toBeGreaterThanOrEqual(all[i - 1]!.end - 1e-9);
    expect(all.at(-1)!.rev).toBe(3);
  });

  it("that leaves the clips shorter than the playhead is silent from there, and the clock goes on for what is left", async () => {
    const { ctx, src, s, go, t0 } = await playing();
    s.change(like(2, "b", 1));
    while (src.pending.length) await src.answer();
    await go(t0 + 1.7);
    expect(heard(ctx).every((n) => n.end <= t0 + 1.6)).toBe(true);
    // A little later for the start anew, never back and never still.
    const at = s.frameAt(P)!;
    expect(at).toBeGreaterThanOrEqual(45);
    await go(t0 + 2.7);
    expect(Math.abs(s.frameAt(P)! - at - 30)).toBeLessThanOrEqual(1);
    expect(s.stalled(P)).toBe(false);
  });

  it("whose sound can't be had stops and says why", async () => {
    const { src, s, errors } = await playing();
    s.change(like(2, "b"));
    src.pending.find((p) => p.pin.revision === 2)!.reject(new Error("engine stopped"));
    await flush();
    expect([errors.length, s.playing]).toEqual([1, false]);
  });

  it("is forgotten by a stop", async () => {
    const { ctx, src, s } = await playing();
    s.change(like(2, "b"));
    const n = ctx.started.length;
    s.stop();
    while (src.pending.length) await src.answer();
    expect(ctx.started).toHaveLength(n);
    expect(s.change(like(3, "c"))).toBe(false);
  });
});

describe("coming in beside the page's own players", () => {
  const RATE = 48000;
  const pin: PreviewPin = { ...pinOf(RATE, [30n, 1n], 20), sound: () => "film" };
  /** The page plays; what it plays at context time 10 is sample 96,000 of the film. */
  const beside = () => {
    const ctx = new FakeCtx(RATE);
    ctx.currentTime = 10;
    const src = new FakeSource();
    const errors: unknown[] = [];
    const s = new Scheduler(ctx, output, src, (e) => errors.push(e));
    const at = s.join(pin, 10, 96_000);
    return { ctx, src, s, at, errors };
  };

  it("is heard only once it is there, at the sample the page has come to, out of silence, and then goes on by itself", async () => {
    const { ctx, src, s, at } = beside();
    // Within a sample: what the clock says is no whole number of them.
    expect(src.asked.map((a) => Math.round((a - 96_000) / 10))).toEqual([192, 2592]);
    await ctx.play(10.3);
    // The picture goes on meanwhile, by the same clock.
    expect([s.heard(P), s.stalled(P), s.frameAt(P), ctx.started]).toEqual([true, false, 69, []]);
    await src.answer();
    await src.answer();
    const when = (await at)!;
    expect(when).toBeCloseTo(10.34, 4);
    const [first] = ctx.started;
    expect(first!.at).toBeCloseTo(when, 9);
    expect(first!.right[0]).toBeCloseTo(1 / 241, 5);
    expect(first!.right[240]).toBe(1);
    while (ctx.currentTime < 14) {
      await ctx.play(ctx.currentTime + 0.05);
      while (src.pending.length) await src.answer();
    }
    for (const [i, n] of ctx.started.entries()) if (i) expect(n.at).toBeCloseTo(ctx.started[i - 1]!.at + ctx.started[i - 1]!.length / RATE, 9);
    expect([s.frameAt(P), s.stats.underruns]).toEqual([180, 0]);
  });

  it("stopped before it is there, nothing of it is heard", async () => {
    const { ctx, src, s, at, errors } = beside();
    await ctx.play(10.12);
    // Play stops where the page had come to.
    expect(s.stop()).toBe(63);
    await src.answer();
    await src.answer();
    expect([await at, ctx.started, errors]).toEqual([null, [], []]);
  });
});
