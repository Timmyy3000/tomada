import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport, initResult, toolResult } from "../engine/__tests__/fakeTransport";
import { HomeLooks } from "../homeLooks";

vi.mock("../host/note", () => ({ note: vi.fn() }));

const film = { name: "Low tide", counts: { layers: 1 }, timeline: { frame_rate: "30000/1001", clip_count: 4, frames: 900 } };
const drawn = (id: number, words: string) => ({ jsonrpc: "2.0", id, result: { content: [{ type: "text", text: "{}" }, { type: "image", data: btoa(words), mimeType: "image/png" }], isError: false } });
const refused = (id: number, code: string) => toolResult(id, { error: { code, message: "no" } }, true);
type Answer = (tool: string, args: Record<string, unknown>, id: number) => unknown;

/** Engines that answer `answer`; a picture that says "plain" has nothing in it. */
function setup(answer: Answer) {
  const engines: { root: string; t: FakeTransport }[] = [];
  const looks = new HomeLooks(
    async (root) => {
      const t = new FakeTransport();
      t.responder = (m) => (m.method === "initialize" ? initResult(m.id!) : answer(String(m.params!.name), m.params!.arguments as Record<string, unknown>, m.id!));
      engines.push({ root, t });
      return t;
    },
    async (b) => ((await b.text()) === "plain" ? null : b),
  );
  const calls = () => engines.flatMap(({ t }) => t.sent.filter((m) => m.method === "tools/call").map((m) => [m.params!.name, m.params!.arguments] as [string, Record<string, unknown>]));
  return { looks, engines, calls };
}
const live = () => new AbortController().signal;
const plays: Answer = (tool, args, id) => (tool === "project_status" ? toolResult(id, film) : drawn(id, `frame ${args.frame}`));
const settled = () => vi.advanceTimersByTimeAsync(1000);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe("a look at a project for Home", () => {
  it("says what the film is and gives a picture from a little way in, asking for nothing that writes", async () => {
    const { looks, calls } = setup(plays);
    const look = looks.look("/w", "a.toma", undefined, live());
    await settled();
    const found = await look;
    expect(found).toMatchObject({ name: "Low tide", duration: 900, empty: false, frame: 29 });
    expect((found as { fps: number }).fps).toBeCloseTo(29.97);
    expect(await (found as { picture: Blob }).picture.text()).toBe("frame 29");
    // No output, no cache: the picture comes in the reply.
    expect(calls()).toEqual([["project_status", { project: "a.toma", detail: "start" }], ["render_png", { project: "a.toma", clean: true, frame: 29 }]]);
  });

  it("starts where the playhead stood, and looks on past what is black or can't be drawn here", async () => {
    const { looks, calls } = setup((tool, args, id) => (tool === "project_status" ? toolResult(id, film) : args.frame === 300 ? drawn(id, "plain") : args.frame === 330 ? refused(id, "effect_not_allowed") : drawn(id, "a face")));
    const look = looks.look("/w", "a.toma", 300, live());
    await settled();
    expect(await look).toMatchObject({ frame: 360 });
    expect(calls().slice(1).map(([, a]) => a.frame)).toEqual([300, 330, 360]);
  });

  it("tells an empty one, one that can't be read and one from a newer Tomada, and draws none of them", async () => {
    const { looks, calls } = setup((_, args, id) => (args.project === "empty.toma" ? toolResult(id, { counts: { layers: 0 }, timeline: { frame_rate: "30", clip_count: 0, frames: 0 } }) : refused(id, args.project === "new.toma" ? "newer_format" : "corrupt")));
    const all = Promise.all(["empty.toma", "new.toma", "torn.toma"].map((p) => looks.look("/w", p, undefined, live())));
    await settled();
    expect(await all).toEqual([{ duration: 0, fps: 30, empty: true, frame: 0, picture: null }, "newer", "unreadable"]);
    expect(calls().every(([tool]) => tool === "project_status")).toBe(true);
  });

  it("waits until Home is there, takes one project at a time, and leaves out those that went out of sight", async () => {
    let answer: (() => void) | null = null;
    const { looks, engines, calls } = setup((tool, args, id) => {
      if (tool !== "project_status") return plays(tool, args, id);
      answer = () => engines[0]!.t.emit(toolResult(id, film));
      return undefined;
    });
    const gone = new AbortController();
    const all = [looks.look("/w", "a.toma", undefined, live()), looks.look("/w", "b.toma", undefined, gone.signal), looks.look("/w", "c.toma", undefined, live())];
    await vi.advanceTimersByTimeAsync(500);
    expect(engines).toHaveLength(0);
    await settled();
    expect(calls()).toHaveLength(1);
    gone.abort();
    answer!();
    await settled();
    expect(await all[1]).toBeNull();
    expect(calls().map(([, a]) => a.project)).toEqual(["a.toma", "a.toma", "c.toma"]);
    answer!();
    await settled();
    expect(await all[2]).toMatchObject({ name: "Low tide" });
    expect(engines).toHaveLength(1);
    // Nobody scrolls on: its memory is given back.
    await vi.advanceTimersByTimeAsync(6000);
    expect(engines[0]!.t.closed).toBe(true);
  });

  it("stops at once when a project is opened, with all that waited, and can go on later", async () => {
    let silent = true;
    const { looks, engines } = setup((tool, args, id) => (silent ? undefined : plays(tool, args, id)));
    const all = [looks.look("/w", "a.toma", undefined, live()), looks.look("/w", "b.toma", undefined, live())];
    await settled();
    looks.stop();
    expect(await Promise.all(all)).toEqual([null, null]);
    expect([engines.length, engines[0]!.t.closed]).toEqual([1, true]);
    silent = false;
    const again = looks.look("/w", "b.toma", undefined, live());
    await settled();
    expect(await again).toMatchObject({ name: "Low tide" });
    expect(engines).toHaveLength(2);
  });

  it("gives up on one that takes too long or brings the engine down, and the next gets a new engine", async () => {
    const { looks, engines } = setup((tool, args, id) => {
      if (args.project === "slow.toma") return undefined;
      if (args.project === "bad.toma") return void queueMicrotask(() => engines.at(-1)!.t.exit(1));
      return plays(tool, args, id);
    });
    const [slow, bad, good] = ["slow.toma", "bad.toma", "good.toma"].map((p) => looks.look("/w", p, undefined, live()));
    const failed = Promise.allSettled([slow, bad]);
    await vi.advanceTimersByTimeAsync(25_000);
    expect((await failed).map((r) => (r as PromiseRejectedResult).reason.code)).toEqual(["timeout", "engine_exited"]);
    expect(await good).toMatchObject({ name: "Low tide" });
    expect(engines).toHaveLength(3);
    expect(engines[0]!.t.closed).toBe(true);
  });

  it("has an engine of the folder each project is in", async () => {
    const { looks, engines } = setup(plays);
    const all = Promise.all([looks.look("/w", "a.toma", undefined, live()), looks.look("/films", "b.toma", undefined, live())]);
    await vi.advanceTimersByTimeAsync(2000);
    await all;
    expect(engines.map((e) => [e.root, e.t.closed])).toEqual([["/w", true], ["/films", false]]);
  });
});
