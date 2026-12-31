import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LiveEngine, sizes, type LivePlace, type LiveTransport } from "../engine";
import { layout } from "../frames";
import { MadeUpEngine } from "../madeUp";
import { note } from "../../adapter/host/note";

vi.mock("../../adapter/host/note", () => ({ note: vi.fn() }));

const film = { width: 1920, height: 1080 };
const place: LivePlace = { project: "film.toma", revision: 4, frame: 10, playing: false, fps: 30, film, view: { width: 64, height: 36 } };

/** A process that notes its lines, and draws only when told to. */
function made() {
  const lines: { do: string; id: number; frame?: number; revision?: number; width?: number; height?: number }[] = [];
  let hear: (line: string) => void = () => {};
  let exit: () => void = () => {};
  const ring = new MadeUpEngine(1920, 1080);
  const transport: LiveTransport = {
    send: (line) => void lines.push(JSON.parse(line)),
    onLine: (cb) => (hear = cb),
    onExit: (cb) => (exit = () => cb(1, "")),
    close: vi.fn(),
    release: vi.fn(),
    open: async (id, line, bytes) => {
      expect(bytes).toBe(layout(1920, 1080)!.bytes);
      lines.push(JSON.parse(line));
      queueMicrotask(() => hear(JSON.stringify({ id, opened: { frames: 300, frame_rate: "30" } })));
      return ring.memory;
    },
  };
  return {
    lines,
    transport,
    say: (o: object) => hear(JSON.stringify(o)),
    exit: () => exit(),
    last: () => lines.at(-1)!,
    /** Draw a frame for the newest request, or an older one. */
    draw: (frame: number, request = lines.at(-1)!.id, revision = 4) => ring.put({ request, frame, revision, width: 2, height: 2, part: 1, ready: 0, heard: 0 }, new Uint8Array(16)),
  };
}

/** WebGL as far as the view goes. */
const gl = new Proxy({} as Record<string, unknown>, { get: (t, p: string) => (p in t ? t[p] : p === "getProgramParameter" ? () => true : /^[A-Z_0-9]+$/.test(p) ? 1 : () => ({})) });
beforeEach(() => void vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(gl as never));
afterEach(() => vi.restoreAllMocks());

const settled = () => new Promise((r) => setTimeout(r, 0));

async function open(first = place) {
  const engine = made();
  let now = 0;
  const start = vi.fn(async () => engine.transport);
  const canvas = document.createElement("canvas");
  const live = new LiveEngine(canvas, start, () => {}, () => now);
  live.wake = vi.fn();
  live.show(first);
  await settled();
  return { ...engine, canvas, live, start, wait: (ms: number) => (now += ms) };
}

describe("the live preview's engine", () => {
  it("is asked for no more than the viewer shows, and never more than full HD", () => {
    expect(sizes(film, { width: 960, height: 540 })).toEqual({ most: film, asked: { width: 960, height: 540 } });
    expect(sizes({ width: 3840, height: 2160 }, { width: 5000, height: 3000 })).toEqual({ most: film, asked: film });
    expect(sizes({ width: 1080, height: 1920 }, { width: 300, height: 533 }).asked).toEqual({ width: 300, height: 534 });
  });

  it("leaves its engine for the next project once it has answered everything", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    e.live.close();
    expect(e.last()).toMatchObject({ do: "close" });
    expect(e.transport.close).toHaveBeenCalledWith(e.last().id);
    const next = await open();
    // The same engine would hear these: they go up from the last project's.
    expect(next.lines[0]!.id).toBeGreaterThan(e.last().id);
  });

  it("asks again for the same place when another film took the file's place, and shows nothing of the last one meanwhile", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    const asked = e.last().id;
    e.live.show({ ...place });
    expect(e.last().id).toBe(asked);
    e.live.show({ ...place, copy: 1 });
    expect(e.live.covers).toBe(false);
    expect(e.last()).toMatchObject({ do: "show", frame: 10, revision: 4 });
    expect(e.last().id).toBeGreaterThan(asked);
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
  });

  it("never passes on one that had a fault, also when a picture came after it", async () => {
    const e = await open();
    e.say({ id: e.last().id, failed: { code: "gpu_lost", message: "" } });
    e.live.retry();
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    e.live.close();
    expect(e.transport.close).toHaveBeenCalledWith(undefined);
  });

  it("nor one that owes a picture for long", async () => {
    const e = await open();
    e.wait(5000);
    e.live.close();
    expect(e.transport.close).toHaveBeenCalledWith(undefined);
  });

  describe("whose engine never answers an open", () => {
    /** The native side is done with the line at once; the engine says nothing. */
    const silent = () => ({ ...made().transport, close: vi.fn(), open: vi.fn(async (_id: number) => null) });
    const canvas = () => document.createElement("canvas");
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());

    it("ends it with the project: the next one gets another", async () => {
      const engine = silent();
      const live = new LiveEngine(canvas(), async () => engine, () => {});
      live.show(place);
      await vi.advanceTimersByTimeAsync(100);
      expect(engine.open).toHaveBeenCalledTimes(1);
      live.close();
      expect(engine.close).toHaveBeenCalledWith(undefined);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(engine.close).toHaveBeenCalledTimes(1);
    });

    it("counts that as a fault after a while, and goes on with another", async () => {
      const engines = [silent(), silent()];
      const start = vi.fn();
      const live = new LiveEngine(canvas(), async () => (start(), engines[start.mock.calls.length - 1]!), () => {});
      live.show(place);
      await vi.advanceTimersByTimeAsync(14_000);
      expect(engines[0]!.close).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(2000);
      expect(engines[0]!.close).toHaveBeenCalledTimes(1);
      expect([start.mock.calls.length, engines[1]!.open.mock.calls.length, live.counts.failed]).toEqual([2, 1, 1]);
      live.close();
    });

    it("keeps count of each open: the answer to an older one is none to a newer", async () => {
      let hear: (line: string) => void = () => {};
      const engine = { ...silent(), onLine: (cb: (line: string) => void) => (hear = cb) };
      const live = new LiveEngine(canvas(), async () => engine, () => {});
      live.show(place);
      await vi.advanceTimersByTimeAsync(0);
      live.show({ ...place, project: "other.toma" });
      await vi.advanceTimersByTimeAsync(0);
      expect(engine.open).toHaveBeenCalledTimes(2);
      hear(JSON.stringify({ id: engine.open.mock.calls[0]![0], opened: {} }));
      live.close();
      expect(engine.close).toHaveBeenCalledWith(undefined);
    });
  });

  it("shows a frame once it is there, and keeps it until a newer right one is", async () => {
    const e = await open();
    expect(e.lines.map((l) => l.do)).toEqual(["open", "show"]);
    expect(e.last()).toMatchObject({ frame: 10, revision: 4, width: 64, height: 36 });
    expect(e.live.covers).toBe(false);
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    // An edit: the old picture stays, and a late frame from before it is not taken for the new one.
    const before = e.last().id;
    e.live.show({ ...place, revision: 5 });
    expect(e.last()).toMatchObject({ do: "show", revision: 5 });
    e.draw(10, before);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    expect(e.live.shown).toMatchObject({ revision: 4 });
    e.draw(10, e.last().id, 5);
    e.live.tick(10);
    expect(e.live.shown).toMatchObject({ revision: 5 });
  });

  it("scrubs to the newest place, and lets each picture arrive before the next is asked for", async () => {
    const e = await open();
    for (const frame of [20, 30, 40]) e.live.show({ ...place, frame });
    expect(e.last().frame).toBe(10);
    e.draw(10);
    e.live.tick(40);
    expect(e.live.shown!.frame).toBe(10);
    expect(e.last().frame).toBe(40);
    // One that never comes does not hold the hand up for ever.
    e.live.show({ ...place, frame: 50 });
    e.live.tick(50);
    expect(e.last().frame).toBe(40);
    e.wait(2000);
    e.live.tick(50);
    expect(e.last().frame).toBe(50);
  });

  it("plays by the clock it is given: late frames are skipped, and a jump is a new request", async () => {
    const e = await open({ ...place, playing: true });
    const play = e.last();
    expect(play).toMatchObject({ do: "play", frame: 10 });
    for (const f of [10, 11, 12, 13]) e.draw(f);
    e.live.tick(10);
    expect(e.live.shown!.frame).toBe(10);
    e.live.show({ ...place, playing: true, frame: 12 });
    e.live.tick(12);
    expect(e.live.shown!.frame).toBe(12);
    expect(e.live.counts).toMatchObject({ shown: 2, skipped: 1 });
    expect(e.last()).toBe(play);
    // Back, then far ahead.
    e.live.tick(3);
    expect(e.last()).toMatchObject({ do: "play", frame: 3 });
    e.live.tick(200);
    expect(e.last()).toMatchObject({ do: "play", frame: 200 });
    // Paused: that frame, sharp.
    e.live.show({ ...place, frame: 201 });
    expect(e.last()).toMatchObject({ do: "show", frame: 201 });
  });

  it("steps aside without a word when a frame can't be drawn, and is back with the next edit", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    e.live.show({ ...place, frame: 11 });
    e.say({ id: e.last().id, failed: { code: "effect_not_allowed", message: "no" } });
    expect(e.live.covers).toBe(false);
    // Allowed since: the same place once more.
    const { id } = e.last();
    e.live.retry();
    expect(e.last()).toMatchObject({ do: "show", frame: 11 });
    expect(e.last().id).toBeGreaterThan(id);
    e.live.show({ ...place, revision: 5, frame: 11 });
    e.draw(11, e.last().id, 5);
    e.live.tick(11);
    expect(e.live.covers).toBe(true);
  });

  it("never leaves the picture from before an edit standing as if it were right", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    e.live.show({ ...place, revision: 5 });
    e.wait(3000);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    e.wait(2000);
    e.live.tick(10);
    expect(e.live.covers).toBe(false);
    // It comes after all.
    e.draw(10, e.last().id, 5);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    expect(e.live.shown!.revision).toBe(5);
    // Standing still is not being late.
    e.wait(60_000);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
  });

  it("shows an edit made while playing from the next picture on, and steps aside when pictures stop coming", async () => {
    const e = await open({ ...place, playing: true });
    for (const f of [10, 11, 12]) e.draw(f);
    e.live.tick(10);
    const before = e.last().id;
    e.live.show({ ...place, playing: true, frame: 11, revision: 5 });
    expect(e.last()).toMatchObject({ do: "play", frame: 11, revision: 5 });
    // Frames of the old state that are there already are not shown any more.
    e.live.tick(12);
    expect(e.live.shown).toMatchObject({ frame: 10, request: before });
    e.draw(12, e.last().id, 5);
    e.live.tick(12);
    expect(e.live.shown).toMatchObject({ frame: 12, revision: 5 });
    // The sound waits: nothing is due. It goes on and no picture comes: that is.
    e.wait(10_000);
    e.live.tick(12);
    e.live.tick(13);
    expect(e.live.covers).toBe(true);
    e.wait(5000);
    e.live.tick(20);
    expect(e.live.covers).toBe(false);
  });

  it("starts an engine that stopped again, but not for ever", async () => {
    const e = await open();
    for (let i = 0; i < 5; i++) {
      e.exit();
      await settled();
    }
    expect(e.start).toHaveBeenCalledTimes(3);
    expect(e.live.covers).toBe(false);
  });

  it("covers again only with a picture of the new engine", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    e.exit();
    await settled();
    e.live.tick(10);
    expect(e.last().do).toBe("show");
    expect(e.live.covers).toBe(false);
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
  });

  it("goes on without an engine that can't start", async () => {
    const start = vi.fn(async () => Promise.reject(new Error("no such program")));
    const live = new LiveEngine(document.createElement("canvas"), start, () => {});
    live.show(place);
    await settled();
    live.show({ ...place, frame: 11 });
    await settled();
    expect(start).toHaveBeenCalledTimes(1);
    expect(live.covers).toBe(false);
  });

  it("never shows the picture from before something else was on screen, whatever was edited meanwhile", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    e.live.show(null);
    e.live.show({ ...place, revision: 5 });
    expect(e.live.covers).toBe(false);
    e.draw(10, e.last().id, 5);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
  });

  it("never shows the picture from before a failure after the next edit", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    e.live.show({ ...place, frame: 11 });
    e.say({ id: e.last().id, failed: { code: "render", message: "no" } });
    e.live.show({ ...place, frame: 11, revision: 5 });
    expect(e.live.covers).toBe(false);
  });

  it("plays up to the last frame there is before one that can't be drawn, and then steps aside at once", async () => {
    const e = await open({ ...place, playing: true });
    for (const f of [10, 11, 12]) e.draw(f);
    e.live.tick(10);
    e.say({ id: e.last().id, failed: { code: "render", message: "no" } });
    for (const f of [11, 12]) {
      e.live.tick(f);
      expect(e.live.shown!.frame).toBe(f);
      expect(e.live.covers).toBe(true);
    }
    e.live.tick(13);
    expect(e.live.covers).toBe(false);
    expect(e.live.counts.failed).toBe(1);
    e.live.tick(14);
    expect(e.live.counts.failed).toBe(1);
    // A jump past it is asked for as ever.
    e.live.tick(100);
    e.draw(100);
    e.live.tick(100);
    expect(e.live.covers).toBe(true);
  });

  it("steps aside while the canvas is lost, and asks for the picture again once it is back", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    const { id } = e.last();
    e.canvas.dispatchEvent(new Event("webglcontextlost", { cancelable: true }));
    expect(e.live.covers).toBe(false);
    expect(e.live.blank).toBe(true);
    expect(e.live.busy).toBe(false);
    e.live.show({ ...place, frame: 12 });
    expect(e.last().id).toBe(id);
    e.canvas.dispatchEvent(new Event("webglcontextrestored"));
    expect(e.last()).toMatchObject({ do: "show", frame: 12 });
    e.draw(12);
    e.live.tick(12);
    expect(e.live.covers).toBe(true);
  });

  it("hears a canvas lost and restored between two engines, and draws on it with the next", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    let go: () => void = () => {};
    e.start.mockImplementationOnce(() => new Promise((r) => (go = () => r(e.transport))));
    e.exit();
    const lost = new Event("webglcontextlost", { cancelable: true });
    e.canvas.dispatchEvent(lost);
    // Else the browser never gives it back.
    expect(lost.defaultPrevented).toBe(true);
    expect(e.live.blank).toBe(true);
    e.canvas.dispatchEvent(new Event("webglcontextrestored"));
    // It can be drawn on, but nothing has been yet.
    expect(e.live.blank).toBe(true);
    go();
    await settled();
    e.draw(10);
    e.live.tick(10);
    expect(e.live.covers).toBe(true);
    expect(e.live.blank).toBe(false);
  });

  it("asks again in the new memory when another place was asked for before it came", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    // Another shape of the film: its opening is answered before its memory is there.
    const open_ = e.transport.open;
    let give: () => void = () => {};
    e.transport.open = async (id, line) => {
      e.lines.push(JSON.parse(line));
      await new Promise<void>((r) => (give = r));
      return open_(id, line, layout(1920, 1080)!.bytes);
    };
    e.live.show({ ...place, film: { width: 1080, height: 1920 } });
    e.say({ id: e.last().id, opened: { frames: 300, frame_rate: "30" } });
    const { id } = e.last();
    give();
    await settled();
    expect(e.last()).toMatchObject({ do: "show", frame: 10 });
    expect(e.last().id).toBeGreaterThan(id);
    e.draw(10);
    e.live.tick(10);
    expect(e.live.shown!.request).toBe(e.last().id);
  });

  it("has something to do only while it plays or a picture is still to come", async () => {
    const e = await open();
    expect(e.live.wake).toHaveBeenCalled();
    expect(e.live.busy).toBe(true);
    e.draw(10);
    e.live.tick(10);
    expect(e.live.busy).toBe(false);
    e.live.show({ ...place, frame: 11 });
    expect(e.live.busy).toBe(true);
    e.say({ id: e.last().id, failed: { code: "render", message: "no" } });
    expect(e.live.busy).toBe(false);
    e.live.show({ ...place, frame: 11, playing: true });
    expect(e.live.busy).toBe(true);
    e.live.show(null);
    expect(e.live.busy).toBe(false);
  });

  it("says in the log why it stepped aside, by the code alone", async () => {
    vi.mocked(note).mockClear();
    const e = await open();
    e.say({ id: e.last().id, failed: { code: "media_unreadable", message: "can't read my holiday.mp4" } });
    e.canvas.dispatchEvent(new Event("webglcontextlost", { cancelable: true }));
    e.canvas.dispatchEvent(new Event("webglcontextrestored"));
    expect(vi.mocked(note).mock.calls.map(([t]) => t)).toEqual(["live preview: frames through shared memory", expect.stringMatching(/^live preview steps aside: media_unreadable; still \d+ at frame \d+, the last picture none, waiting 0 ms$/), "live preview: canvas lost", "live preview: canvas back"]);
  });

  it("says in the log where in the film the pictures stopped, and what was the last one", async () => {
    const e = await open({ ...place, playing: true });
    e.draw(10);
    e.live.tick(10);
    vi.mocked(note).mockClear();
    e.live.tick(12);
    e.wait(10_000);
    e.live.tick(20);
    expect(vi.mocked(note).mock.calls.map(([t]) => t)).toEqual([expect.stringMatching(new RegExp(`^live preview steps aside: no picture came in time; playing ${e.last().id} at frame 20, the last picture frame 10 of ${e.last().id}, waiting \\d{4,} ms$`))]);
  });

  it("gives the memory back when it reads it no more", async () => {
    const e = await open();
    e.live.close();
    expect(e.transport.release).toHaveBeenCalledTimes(1);
    const again = await open();
    again.exit();
    expect(again.transport.release).toHaveBeenCalledTimes(1);
  });

  it("rests while nothing is to be shown, and stops with the viewer", async () => {
    const e = await open();
    e.live.show(null);
    expect(e.last().do).toBe("rest");
    e.live.show(place);
    expect(e.last().do).toBe("show");
    e.live.close();
    expect(e.transport.close).toHaveBeenCalled();
  });

  it("goes down by itself where the film is too much while it plays, and is sharp again at rest", async () => {
    const e = await open({ ...place, playing: true });
    e.live.prefer("auto");
    const first = e.last();
    expect(first).toMatchObject({ do: "play" });
    expect(first).not.toHaveProperty("quality");
    let frame = 10;
    // Every fifth frame comes in time.
    const plays = (n: number, every: number) => {
      for (const until = frame + n; frame < until; frame++) {
        if (frame % every === 0) e.draw(frame);
        e.wait(1000 / 30);
        e.live.tick(frame);
      }
    };
    plays(95, 5);
    expect(e.live.draws).toBe("half");
    expect(e.last()).toMatchObject({ do: "play", quality: 0.5, width: first.width, height: first.height });
    // The last picture stays till the next is there.
    expect(e.live.covers).toBe(true);
    // It keeps up at that: nothing more is asked for.
    const asked = e.lines.length;
    plays(150, 1);
    expect(e.lines.length).toBe(asked);
    e.live.show({ ...place, frame });
    expect(e.last()).toMatchObject({ do: "show", quality: 0.5, width: first.width });
    // Another film begins at full again.
    e.live.show({ ...place, project: "other.toma" });
    expect(e.live.draws).toBe("full");
  });

  it("leaves a sharp picture alone when another quality is picked, and uses it from the next one on", async () => {
    const e = await open();
    e.draw(10);
    e.live.tick(10);
    const asked = e.lines.length;
    e.live.prefer("quarter");
    expect(e.lines.length).toBe(asked);
    e.live.show({ ...place, frame: 40 });
    expect(e.last()).toMatchObject({ do: "show", frame: 40, quality: 0.25 });
    // Not sharp yet: the choice counts at once.
    e.live.prefer("half");
    e.wait(2000);
    e.live.tick(40);
    expect(e.last()).toMatchObject({ do: "show", frame: 40, quality: 0.5 });
  });
});
