import { expect, it, vi } from "vitest";
import { LiveEngines } from "../ahead";
import type { LiveTransport } from "../engine";

/** A folder's engines: how they are started, and those that run. */
function folder() {
  const running = new Set<LiveTransport>();
  const exits: (() => void)[] = [];
  const stuck = { now: false };
  const start = vi.fn(async () => {
    const e: LiveTransport = {
      send: () => {},
      // It says at once that it let go, unless it is stuck.
      onLine: (cb) => stuck.now || queueMicrotask(() => cb('{"id":9,"closed":{}}')),
      onExit: (cb) => exits.push(() => cb(1, "")),
      open: async () => null,
      close: async () => void running.delete(e),
    };
    running.add(e);
    return e;
  });
  return { start, running, exits, stuck };
}
const settled = () => new Promise((r) => setTimeout(r, 0));

it("keeps one engine waiting, whichever folder is opened", async () => {
  const engines = new LiveEngines();
  const folders = [folder(), folder(), folder()];
  for (const f of folders) engines.ready(f.start);
  await settled();
  expect(folders.map((f) => f.running.size)).toEqual([1, 0, 0]);
});

it("hands the same engine from project to project, and starts none beside it", async () => {
  const engines = new LiveEngines();
  const [a, b] = [folder(), folder()];
  engines.ready(a.start);
  for (let i = 0; i < 3; i++) {
    const mine = await engines.take(b.start);
    engines.ready(b.start);
    await mine.close(9);
    // Said twice, it is not given away twice.
    await mine.close(9);
  }
  expect([a.start.mock.calls.length, b.start.mock.calls.length, a.running.size]).toEqual([1, 0, 1]);
});

it("opens in the folder of the project that has it, and tells the last one nothing more", async () => {
  const engines = new LiveEngines();
  const opened: unknown[] = [];
  const hear: ((line: string) => void)[] = [];
  const e: LiveTransport = { send: () => {}, onLine: (cb) => hear.push(cb), onExit: () => {}, open: async (...a) => (opened.push(a), null), close: () => {} };
  const [first, second] = [vi.fn(), vi.fn()];
  const one = await engines.take(async () => e, "C:/one");
  one.onLine(first);
  await one.close(9);
  hear.forEach((h) => h('{"id":9,"closed":{}}'));
  const two = await engines.take(async () => e, "D:/two");
  two.onLine(second);
  await two.open(7, "{}", 64);
  hear.forEach((h) => h("said"));
  expect(opened).toEqual([[7, "{}", 64, "D:/two"]]);
  expect([first.mock.calls.length, second.mock.calls.length]).toEqual([0, 1]);
});

it("ends one that is not well, one there is no place for, and every one once the live preview is off", async () => {
  let on = true;
  const engines = new LiveEngines(() => on);
  const a = folder();
  await engines.take(a.start).then((e) => e.close());
  expect(a.running.size).toBe(0);
  const [one, two] = [await engines.take(a.start), await engines.take(a.start)];
  // Another project still has one: no second waits beside it.
  await one.close(9);
  expect(a.running.size).toBe(1);
  await two.close(9);
  expect(a.running.size).toBe(1);
  const last = await engines.take(a.start);
  on = false;
  await last.close(9);
  expect(a.running.size).toBe(0);
});

it("gives nobody one that broke down, in use or waiting, and counts it once", async () => {
  const engines = new LiveEngines();
  const a = folder();
  const mine = await engines.take(a.start);
  a.exits[0]!();
  await mine.close(9);
  engines.ready(a.start);
  await settled();
  expect(a.start).toHaveBeenCalledTimes(2);
  a.exits.at(-1)!();
  await engines.take(a.start);
  expect(a.start).toHaveBeenCalledTimes(3);
  await expect(new LiveEngines().take(async () => Promise.reject(new Error("no such program")))).rejects.toThrow("no such program");
});

it("starts again after one that could not get ready", async () => {
  const engines = new LiveEngines();
  const a = folder();
  engines.ready(async () => Promise.reject(new Error("no such program")));
  await settled();
  await engines.take(a.start);
  expect(a.start).toHaveBeenCalledTimes(1);
});

it("ends one that never says it has let go, and starts another for the project that waits", async () => {
  vi.useFakeTimers();
  try {
    const engines = new LiveEngines();
    const a = folder();
    a.stuck.now = true;
    await engines.take(a.start).then((e) => e.close(9));
    const next = engines.take(a.start);
    await vi.advanceTimersByTimeAsync(900);
    expect(a.start).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(200);
    await next;
    expect([a.start.mock.calls.length, a.running.size]).toEqual([2, 1]);
  } finally {
    vi.useRealTimers();
  }
});
