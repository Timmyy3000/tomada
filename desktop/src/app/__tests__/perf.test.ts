import { beforeEach, describe, expect, it } from "vitest";
import { clear, entries, mark, measure, record, report, span } from "../perf";

beforeEach(() => clear());

describe("perf trace", () => {
  it("records spans, marks and measured promises", async () => {
    const end = span("import.copy", "a.mp4");
    const ms = end();
    expect(ms).toBeGreaterThanOrEqual(0);
    mark("home.usable");
    await measure("project.open", async () => 1, "demo");
    await expect(measure("import.read", async () => Promise.reject(new Error("x")), "b.mp4")).rejects.toThrow("x");
    expect(entries().map((e) => [e.name, e.detail])).toEqual([
      ["import.copy", "a.mp4"],
      ["home.usable", undefined],
      ["project.open", "demo"],
      ["import.read", "b.mp4 (failed)"],
    ]);
  });

  it("keeps only the newest entries in its ring buffer, oldest first", () => {
    for (let i = 0; i < 1100; i++) record("step", i, i + 1, String(i));
    const all = entries();
    expect(all).toHaveLength(1024);
    expect(all[0]!.detail).toBe("76");
    expect(all.at(-1)!.detail).toBe("1099");
  });

  it("writes a plain-text table with a summary per step and the recent entries", () => {
    record("import.read", 0, 100, "a.mp4");
    record("import.read", 0, 300, "b.mp4");
    record("import.copy", 0, 20, "a.mp4");
    const text = report();
    const lines = text.split("\n");
    expect(lines[0]).toBe("Tomada performance report");
    const read = lines.find((l) => l.startsWith("import.read"))!;
    // step, n, median, p95, max, total
    expect(read.split(/\s+/)).toEqual(["import.read", "2", "100", "300", "300", "400"]);
    expect(text).toMatch(/^\s*0\.0\s+20\.0\s+import\.copy\s+a\.mp4$/m);
    expect(text).not.toMatch(/\t/);
  });

  it("is reachable for scripts on window.__tomadaPerf", () => {
    record("x", 0, 1);
    expect(window.__tomadaPerf?.entries().map((e) => e.name)).toEqual(["x"]);
    expect(window.__tomadaPerf?.report()).toContain("x");
  });

  it("costs next to nothing per entry", () => {
    const t = performance.now();
    for (let i = 0; i < 100_000; i++) span("hot")();
    // Under 20 µs per span even on a loaded box (typically well under 1 µs).
    expect((performance.now() - t) / 100_000).toBeLessThan(0.02);
  });
});
