import { ENGINE_CONTRACT } from "../engineClient";
import { describe, expect, it } from "vitest";
import { PreviewAudio, soundOf, type PreviewPin } from "../previewAudio";
import type { EngineClip, EngineTimeline } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const pin: PreviewPin = { project: "cut.toma", revision: 3, fps: { n: 30n, d: 1n }, rate: 48_000, total: 48_000 * 60 };

describe("preview audio closed while it starts", () => {
  it("ends the engine that comes up after, and leaves the next one alone", async () => {
    const [late, next] = [new FakeTransport(), new FakeTransport()];
    next.responder = (m) => (m.method === "initialize" ? initResult(m.id!) : undefined);
    let up!: (t: FakeTransport) => void;
    const starts = [new Promise<FakeTransport>((r) => (up = r)), Promise.resolve(next)];
    let started = 0;
    const audio = new PreviewAudio(() => starts[started++]!, ENGINE_CONTRACT);
    const first = audio.open();
    audio.close();
    const second = audio.open();
    up(late);
    await expect(first).rejects.toMatchObject({ code: "cancelled" });
    await second;
    expect([late.closed, next.closed]).toEqual([true, false]);
    await audio.open();
    expect(started).toBe(2);
  });
});

describe("preview audio warm", () => {
  it("goes on from end_sample when the engine gives way to a window (0.34), until the range is warm", async () => {
    const t = new FakeTransport();
    const replies = [
      { sources: { reused: 0, decoded: 2 }, yielded: true, end_sample: 67_200 },
      { sources: { reused: 1, decoded: 1 }, yielded: true, end_sample: 134_400 },
      { sources: { reused: 0, decoded: 3 } },
    ];
    t.responder = (m) => (m.method === "initialize" ? initResult(m.id!) : m.method === "tools/call" ? toolResult(m.id!, replies.shift()) : undefined);
    const r = await new PreviewAudio(async () => t, ENGINE_CONTRACT).prewarm(pin, 0, 480_000);
    const warms = t.sent.filter((m) => m.method === "tools/call").map((m) => m.params!.arguments as { start_sample: number; n_samples: number });
    expect(warms.map((w) => [w.start_sample, w.n_samples])).toEqual([
      [0, 480_000],
      [67_200, 412_800],
      [134_400, 345_600],
    ]);
    expect(r).toMatchObject({ reused: 1, decoded: 6 });
  });

  const calls = async (first: unknown) => {
    const t = new FakeTransport();
    const replies = [first];
    // Anything after the first reply would keep going, so a missing guard shows as a second call.
    t.responder = (m) => (m.method === "initialize" ? initResult(m.id!) : m.method === "tools/call" ? toolResult(m.id!, replies.shift() ?? { yielded: true, end_sample: 240_000 }) : undefined);
    await new PreviewAudio(async () => t, ENGINE_CONTRACT).prewarm(pin, 0, 480_000);
    return t.sent.filter((m) => m.method === "tools/call").length;
  };

  it("stops on a yielded reply that didn't move", async () => {
    expect(await calls({ yielded: true, end_sample: 0 })).toBe(1);
  });

  it("stops on a yielded reply that already reached the end of the range", async () => {
    expect(await calls({ yielded: true, end_sample: 480_000 })).toBe(1);
    expect(await calls({ yielded: true, end_sample: 500_000 })).toBe(1);
  });
});

describe("what a timeline sounds like", () => {
  const clip = (over: Partial<EngineClip>): EngineClip => ({ id: "s", media: "m", stream: "audio", track: 0, start: "0", source_in: "0", duration: "4", ...over });
  const film = (over: Partial<EngineTimeline> = {}, sound: Partial<EngineClip> = {}): EngineTimeline => ({ frame_rate: "30", audio_rate: 48000, clips: [clip({ id: "v", stream: "video" }), clip(sound)], ...over });
  const track = { track: 0, role: "dialogue" as const, muted: false, solo: false };
  const was = soundOf(film({ audio_tracks: [track] }));

  it("is the same after an edit of the picture, a caption, a link or a lock", () => {
    const picture = film({ audio_tracks: [{ ...track, locked: true }], captions: { cues: [] } as never }, { link: "l", group: "part 1" });
    picture.clips[0] = clip({ id: "v", stream: "video", start: "1", transform: { x: 4 } as never });
    expect(soundOf(picture)).toBe(was);
    expect(soundOf(picture, ["part 2", "part"])).toBe(was);
  });

  it("is another after one of a sound, its track, the master, or a group hidden with it", () => {
    const others = [
      soundOf(film({ audio_tracks: [track] }, { gain_db: -3 })),
      soundOf(film({ audio_tracks: [track] }, { speed: "2" })),
      soundOf(film({ audio_tracks: [{ ...track, muted: true }] })),
      soundOf(film({ audio_tracks: [track], master_gain_db: -1 })),
      soundOf(film({ audio_tracks: [track] }, { group: "part 1/titles" }), ["part 1"]),
      // What this app doesn't know yet counts.
      soundOf(film({ audio_tracks: [track] }, { pitch: "keep" } as never)),
    ];
    expect(new Set([was, ...others]).size).toBe(7);
  });
});
