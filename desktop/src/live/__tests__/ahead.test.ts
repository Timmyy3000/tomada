import { expect, it, vi } from "vitest";
import { LiveEngines } from "../ahead";
import type { LiveTransport } from "../engine";

/** A folder's engines: how they are started, and those that run. */
function folder() {
  const running = new Set<LiveTransport>();
  const exits: (() => void)[] = [];
  const start = vi.fn(async () => {
    const e: LiveTransport = { send: () => {}, onLine: () => {}, onExit: (cb) => exits.push(() => cb(1, "")), open: async () => null, close: async () => void running.delete(e) };
    running.add(e);
    return e;
  });
  return { start, running, exits };
}
const settled = () => new Promise((r) => setTimeout(r, 0));

it("keeps one engine waiting for all folders, the newest's", async () => {
  const engines = new LiveEngines();
  const folders = [folder(), folder(), folder(), folder()];
  for (const f of folders) engines.ready(f.start);
  await settled();
  expect(folders.map((f) => f.running.size)).toEqual([0, 0, 0, 1]);
  engines.ready(folders[3]!.start);
  expect(folders[3]!.start).toHaveBeenCalledTimes(1);
});

it("gives a project the one waiting, starts none beside it, and leaves none when it is left", async () => {
  const engines = new LiveEngines();
  const [a, b] = [folder(), folder()];
  engines.ready(a.start);
  const mine = await engines.take(a.start);
  expect(a.start).toHaveBeenCalledTimes(1);
  engines.ready(b.start);
  expect(b.start).not.toHaveBeenCalled();
  await mine.close();
  await mine.close();
  expect([a.running.size, b.running.size]).toEqual([0, 0]);
  // Counted once: the next folder's gets ready again.
  engines.ready(b.start);
  await settled();
  expect(b.running.size).toBe(1);
});

it("counts each one taken: closing one of two leaves the other's place", async () => {
  const engines = new LiveEngines();
  const a = folder();
  const [one, two] = [await engines.take(a.start), await engines.take(a.start)];
  await one.close();
  engines.ready(a.start);
  expect(a.start).toHaveBeenCalledTimes(2);
  await two.close();
  engines.ready(a.start);
  expect(a.start).toHaveBeenCalledTimes(3);
});

it("counts one that broke down no more, and only once", async () => {
  const engines = new LiveEngines();
  const a = folder();
  const mine = await engines.take(a.start);
  a.exits[0]!();
  engines.ready(a.start);
  expect(a.start).toHaveBeenCalledTimes(2);
  const next = await engines.take(a.start);
  await mine.close();
  engines.ready(a.start);
  expect(a.start).toHaveBeenCalledTimes(2);
  await next.close();
});

it("closes another folder's waiting one when a project elsewhere opens, and counts none that can't start", async () => {
  const engines = new LiveEngines();
  const [a, b] = [folder(), folder()];
  engines.ready(a.start);
  await engines.take(b.start).then((e) => e.close());
  await settled();
  expect(a.running.size).toBe(0);
  await expect(engines.take(async () => Promise.reject(new Error("no such program")))).rejects.toThrow("no such program");
  engines.ready(a.start);
  expect(a.start).toHaveBeenCalledTimes(2);
});
