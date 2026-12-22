import { ENGINE_CONTRACT } from "../engineClient";
import { describe, expect, it } from "vitest";
import { PreviewAudio, type PreviewPin } from "../previewAudio";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const pin: PreviewPin = { project: "cut.toma", revision: 3, fps: { n: 30n, d: 1n }, rate: 48_000, total: 48_000 * 60 };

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
