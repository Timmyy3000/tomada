import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isBlack, KeptPictures, laterFrame } from "../keptPictures";

/** The browser's Cache, as far as it is used. */
function storage() {
  const kept = new Map<string, Blob>();
  const cache = {
    put: async (at: string, r: { blob(): Promise<Blob> }) => void kept.set(at, await r.blob()),
    match: async (at: string) => (kept.has(at) ? { blob: async () => kept.get(at)! } : undefined),
    delete: async (at: string) => kept.delete(at),
  };
  vi.stubGlobal("caches", { open: async () => cache });
  vi.stubGlobal("Response", class { constructor(private readonly body: Blob) {} blob = async () => this.body; });
  return kept;
}
const live = () => new AbortController().signal;
let made = 0;
beforeEach(() => {
  made = 0;
  vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: () => `blob:${++made}`, revokeObjectURL: vi.fn() }));
});
afterEach(() => vi.unstubAllGlobals());
/** A picture's address says what it is: "black…" is. */
const small = async (url: string) => (url.startsWith("black") ? null : new Blob([url]));

describe("Home's pictures", () => {
  it("keeps the picture at the playhead, one for each project, and gives a new address when it changes", async () => {
    const kept = storage();
    const p = new KeptPictures(small);
    await p.keep("d:/a.toma", "one", async () => null, live());
    expect(await p.url("d:/a.toma")).toBe("blob:1");
    expect(await p.url("d:/a.toma")).toBe("blob:1");
    expect(await p.url("d:/b.toma")).toBeUndefined();
    await p.keep("d:/a.toma", "two", async () => null, live());
    expect(await p.url("d:/a.toma")).toBe("blob:2");
    expect(kept.size).toBe(1);
  });

  it("looks on for one that isn't black, and keeps the one it had when there is none", async () => {
    const kept = storage();
    const p = new KeptPictures(small);
    const asked: number[] = [];
    await p.keep("a", "black", async (s) => (asked.push(s), s < 4 ? "black too" : "a face"), live());
    expect(asked).toEqual([1, 2, 4]);
    expect(await [...kept.values()][0]!.text()).toBe("a face");
    await p.keep("a", "black", async () => null, live());
    expect(await [...kept.values()][0]!.text()).toBe("a face");
  });

  it("goes with its project, and comes back with Undo", async () => {
    storage();
    const p = new KeptPictures(small);
    await p.keep("a", "one", async () => null, live());
    const back = await p.remove("a");
    expect(await p.url("a")).toBeUndefined();
    await back();
    expect(await p.url("a")).toBeDefined();
  });

  it("does nothing once the playhead has gone on, or without storage", async () => {
    const kept = storage();
    const stop = new AbortController();
    stop.abort();
    await new KeptPictures(small).keep("a", "one", async () => null, stop.signal);
    expect(kept.size).toBe(0);
    vi.stubGlobal("caches", undefined);
    const p = new KeptPictures(small);
    await p.keep("a", "one", async () => null, live());
    expect(await p.url("a")).toBeUndefined();
  });

  it("knows black, and where the film ends", () => {
    expect(isBlack([0, 0, 0, 255, 12, 9, 14, 255])).toBe(true);
    expect(isBlack([0, 0, 0, 255, 12, 90, 14, 255])).toBe(false);
    expect([laterFrame(10, 2, 30, 100), laterFrame(50, 2, 30, 100)]).toEqual([70, null]);
  });
});
