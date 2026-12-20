import { describe, expect, it, vi } from "vitest";
import type { MediaAsset } from "../../domain/types";
import { ImportQueue, ImportRefused, Limiter, type ImportEvent, type ImportOne, type ImportSource } from "../importQueue";
import { entries } from "../../app/perf";

const asset = (id: string, name = `${id}.mp4`): MediaAsset => ({ id, name, kind: "video", duration: 30, hasAudio: false, status: "ready", addedAt: 0 });
const src = (name: string): ImportSource => ({ name, path: `/in/${name}` });
const tick = () => new Promise((r) => setTimeout(r, 0));

/** An importOne whose files finish when the test says so. */
function gated(steps: ("copying" | "reading")[] = ["reading"]) {
  const gates = new Map<string, { resolve: (a: MediaAsset) => void; reject: (e: Error) => void }>();
  const started: string[] = [];
  const run: ImportOne = async (_p, source, step) => {
    let result: MediaAsset | undefined;
    for (const s of steps) {
      result = await step(s, () => {
        started.push(`${s}:${source.name}`);
        return new Promise<MediaAsset>((resolve, reject) => gates.set(`${s}:${source.name}`, { resolve, reject }));
      });
    }
    return result!;
  };
  return { run, gates, started };
}

describe("Limiter", () => {
  it("runs at most max at a time, in call order", async () => {
    const l = new Limiter(2);
    const order: number[] = [];
    let live = 0;
    let peak = 0;
    await Promise.all(
      [0, 1, 2, 3, 4].map((i) =>
        l.run(async () => {
          order.push(i);
          peak = Math.max(peak, ++live);
          await tick();
          live--;
        }),
      ),
    );
    expect(peak).toBe(2);
    expect(order).toEqual([0, 1, 2, 3, 4]);
    expect(l.running).toBe(0);
  });
});

describe("ImportQueue", () => {
  it("shows a tile for every file at once, before any work finishes", () => {
    const g = gated();
    const q = new ImportQueue(g.run);
    const changed = vi.fn();
    q.onChange(changed);
    const keys = q.enqueue("p", [src("a.mp4"), src("b.mp4"), src("c.mp4")]);
    // Synchronous: no await happened yet, and no file has finished.
    expect(q.tiles().map((t) => t.name)).toEqual(["a.mp4", "b.mp4", "c.mp4"]);
    expect(q.tiles().every((t) => t.stage === "queued" || t.stage === "reading")).toBe(true);
    expect(keys).toHaveLength(3);
    expect(changed).toHaveBeenCalled();
    expect(entries().some((e) => e.name === "import.tiles" && e.detail === "3 files")).toBe(true);
  });

  it("keeps each step within its concurrency limit", async () => {
    const g = gated(["copying", "reading"]);
    const q = new ImportQueue(g.run, { copying: 3, reading: 2 });
    q.enqueue("p", Array.from({ length: 10 }, (_, i) => src(`f${i}.mp4`)));
    await tick();
    expect(g.started.filter((s) => s.startsWith("copying"))).toHaveLength(3);
    expect(q.tiles().filter((t) => t.stage === "copying")).toHaveLength(3);
    expect(q.tiles().filter((t) => t.stage === "queued")).toHaveLength(7);

    // Finish every copy as it starts; reads pile up behind their own limit of 2.
    for (let round = 0; round < 10; round++) {
      for (const [k, gate] of g.gates) if (k.startsWith("copying")) (g.gates.delete(k), gate.resolve(asset(k)));
      await tick();
      const reading = q.tiles().filter((t) => t.stage === "reading").length;
      expect(reading).toBeLessThanOrEqual(2);
      expect(q.tiles().filter((t) => t.stage === "copying").length).toBeLessThanOrEqual(3);
    }
    expect(g.started.filter((s) => s.startsWith("copying"))).toHaveLength(10);
    expect(g.started.filter((s) => s.startsWith("reading"))).toHaveLength(2);
  });

  it("turns a failure into a tile with the reason, and Retry imports it", async () => {
    let attempts = 0;
    const q = new ImportQueue(async (_p, s, step) =>
      step("reading", async () => {
        if (attempts++ === 0) throw new Error("The file is locked by another app.");
        return asset("m1", s.name);
      }),
    );
    const events: ImportEvent[] = [];
    q.subscribe((e) => events.push(e));
    const [key] = q.enqueue("p", [src("a.mp4")]);
    await tick();
    expect(q.tiles()).toMatchObject([{ key, stage: "failed", reason: "The file is locked by another app.", retryable: true }]);
    expect(events.map((e) => e.type)).toEqual(["failed", "batch"]);

    q.retry(key!);
    expect(q.tiles()[0]!.stage).not.toBe("failed");
    expect(q.tiles()[0]!.reason).toBeUndefined();
    await tick();
    expect(q.tiles()).toEqual([]);
    expect(events.map((e) => e.type)).toEqual(["failed", "batch", "ready", "batch"]);
  });

  it("does not offer Retry for a refused file, and Dismiss removes it", async () => {
    const q = new ImportQueue(async () => {
      throw new ImportRefused("Not a supported video, audio or image file.");
    });
    const [key] = q.enqueue("p", [src("notes.txt")]);
    await tick();
    expect(q.tiles()[0]).toMatchObject({ stage: "failed", retryable: false });
    q.retry(key!);
    expect(q.tiles()[0]!.stage).toBe("failed");
    q.dismiss(key!);
    expect(q.tiles()).toEqual([]);
  });

  it("orders results by the order given, whatever order they finish in", async () => {
    const g = gated();
    let clock = 1000;
    const q = new ImportQueue(g.run, { copying: 4, reading: 4 }, () => clock++);
    const events: ImportEvent[] = [];
    q.subscribe((e) => events.push(e));
    q.enqueue("p", [src("a.mp4"), src("b.mp4"), src("c.mp4")]);
    await tick();
    for (const name of ["c.mp4", "a.mp4", "b.mp4"]) {
      g.gates.get(`reading:${name}`)!.resolve(asset(name, name));
      await tick();
    }
    const ready = events.filter((e) => e.type === "ready").map((e) => (e as { asset: MediaAsset }).asset);
    expect(ready.map((a) => a.name)).toEqual(["c.mp4", "a.mp4", "b.mp4"]);
    // addedAt follows the queue order, so a list sorted by "Date added" shows a, b, c.
    expect([...ready].sort((x, y) => x.addedAt - y.addedAt).map((a) => a.name)).toEqual(["a.mp4", "b.mp4", "c.mp4"]);
    const batch = events.find((e) => e.type === "batch") as Extract<ImportEvent, { type: "batch" }>;
    expect(batch.imported.map((a) => a.name)).toEqual(["a.mp4", "b.mp4", "c.mp4"]);
    expect(batch.failed).toEqual([]);
  });

  it("announces a ready asset before its tile goes, so nothing blinks out", async () => {
    const q = new ImportQueue(async (_p, s, step) => step("reading", async () => asset("m1", s.name)));
    let tilesAtReady = -1;
    q.subscribe((e) => {
      if (e.type === "ready") tilesAtReady = q.tiles().length;
    });
    q.enqueue("p", [src("a.mp4")]);
    await tick();
    expect(tilesAtReady).toBe(1);
    expect(q.tiles()).toEqual([]);
  });

  it("traces each step per file", async () => {
    const q = new ImportQueue(async (_p, s, step) => {
      await step("copying", async () => "media/x");
      return step("reading", async () => asset("m-trace", s.name));
    });
    q.enqueue("p", [src("trace.mp4")]);
    await tick();
    await tick();
    const mine = entries().filter((e) => e.detail === "trace.mp4").map((e) => e.name);
    expect(mine).toEqual(expect.arrayContaining(["import.copy", "import.read", "import.ready"]));
  });
});
