import { describe, expect, it, vi } from "vitest";
import { ENGINE_CONTRACT, EngineClient } from "../engineClient";
import { sequenceDuration } from "../../../domain/edits";
import { MOST_BYTES, PreviewStore, type PreviewFile } from "../previewStore";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const state = { canvas: { width: 1920, height: 1080 }, layers: [{ id: "t", kind: "text" }], something_new: { a: 1 }, timeline: { frame_rate: "30000/1001", audio_rate: 48000, clips: [] } };

function transport(calls: { name: string; args: Record<string, unknown> }[]) {
  const t = new FakeTransport();
  t.responder = (m) => {
    if (m.method === "initialize") return initResult(m.id!, ENGINE_CONTRACT);
    const { name, arguments: args } = m.params as { name: string; arguments: Record<string, unknown> };
    calls.push({ name, args });
    return toolResult(m.id!, name === "project_status" ? { contract: ENGINE_CONTRACT, revision: 7, head_revision: 7, state_hash: "h", state, media: [], branches: [{ name: "main", tip: 7, can_undo: false, can_redo: false }] } : {});
  };
  return t;
}

it("hands on the whole state, and draws the shown revision in an engine of its own", async () => {
  const [edits, drawing]: { name: string; args: Record<string, unknown> }[][] = [[], []];
  const spawn = vi.fn(async () => transport(drawing!));
  const files: PreviewFile[] = [];
  const disk = { folder: ".p/run", files, remove: async () => {}, bytes: async () => 10, free: async () => null };
  const open = async () => {
    const client = new EngineClient(transport(edits!), "/ws", { exportEngine: spawn, previewFolder: async () => disk, mediaUrl: (abs) => `asset://${abs}` });
    expect(client.enginePicture("film.toma")).toBeNull();
    await client.openProject("film.toma");
    return client.enginePicture("film.toma")!;
  };
  const picture = await open();
  expect(picture.state).toEqual(state);
  expect(await picture.drawn(["s"])).toEqual(new Map());
  expect(spawn).not.toHaveBeenCalled();

  const signal = new AbortController().signal;
  expect(await picture.frame(12, "f", signal)).toBe("asset:///ws/.p/run/f.png");
  const url = await picture.stretch(60, 120, "s", signal);
  const name = /^asset:\/\/\/ws\/\.p\/run\/(part-\w+-s\.mp4)$/.exec(url)![1]!;
  expect(drawing).toEqual([
    { name: "render_png", args: { project: "film.toma", revision: 7, output: ".p/run/f.png", overwrite: true, frame: 12 } },
    { name: "render_range", args: { project: "film.toma", revision: 7, output: `.p/run/${name}`, overwrite: true, start: "1001/500", end: "1001/250", minutes: 0 } },
  ]);
  expect(edits!.map((c) => c.name)).toEqual(["project_status"]);
  expect(spawn).toHaveBeenCalledTimes(1);

  // Found again when the film is closed and opened, and by a later run.
  expect(await picture.drawn(["s", "t"])).toEqual(new Map([["s", url]]));
  files.push({ name, bytes: 10, at: 1 });
  expect(await (await open()).drawn(["s"])).toEqual(new Map([["s", url]]));
});

describe("the preview folder's size", () => {
  const MB = 1024 ** 2;
  const folder = (free: number | null, files: [string, number, number][], locked: string[] = []) => {
    const removed: string[] = [];
    const store = new PreviewStore({
      folder: ".p",
      files: files.map(([name, bytes, at]) => ({ name, bytes, at })),
      remove: async (n) => (locked.includes(n) ? Promise.reject(new Error("in use")) : void removed.push(n)),
      bytes: async () => MB,
      free: async () => free,
    });
    return { store, removed };
  };

  it("is at most a tenth of the free space, or 5 GB", async () => {
    const files: [string, number, number][] = [["part-a-1", 50 * MB, 1], ["part-a-2", 50 * MB, 2]];
    const fits = async (free: number | null, list = files) => (await folder(free, list).store.room("part-a-", new Set(["part-a-1", "part-a-2"]), [])).fits;
    expect([await fits(1501 * MB), await fits(1499 * MB), await fits(null)]).toEqual([true, false, true]);
    expect(await fits(900 * 1024 * MB, [["part-a-1", MOST_BYTES / 2, 1], ["part-a-2", MOST_BYTES / 2, 2]])).toBe(false);
  });

  it("gives up older edits first, then other projects' oldest, then what the caller can spare; never the rest", async () => {
    const f = folder(1000 * MB, [["part-a-old", 25 * MB, 9], ["part-b-new", 25 * MB, 5], ["part-b-older", 25 * MB, 3], ["part-a-far", 25 * MB, 1], ["part-a-near", 25 * MB, 1]]);
    const keep = new Set(["part-a-far", "part-a-near"]);
    expect(await f.store.room("part-a-", keep, ["part-a-far"])).toEqual({ removed: ["part-a-old", "part-b-older"], fits: true });
    const tight = folder(300 * MB, [["part-b-1", 25 * MB, 5], ["part-a-far", 25 * MB, 1], ["part-a-near", 25 * MB, 1]]);
    expect(await tight.store.room("part-a-", keep, ["part-a-far"])).toEqual({ removed: ["part-b-1", "part-a-far"], fits: false });
    expect(tight.store.has("part-a-near")).toBe(true);
  });

  it("deletes what the project's plan no longer uses, and only its own; one in use is tried again", async () => {
    const f = folder(null, [["part-a-1", 1, 1], ["part-a-2", 1, 1], ["part-a-3", 1, 1], ["part-b-1", 1, 1], ["frame-x-0.png", 1, 1]], ["part-a-3"]);
    await f.store.prune("part-a-", new Set(["part-a-1"]));
    expect(f.removed).toEqual(["part-a-2"]);
    expect(["part-a-1", "part-a-3", "part-b-1", "frame-x-0.png"].every((n) => f.store.has(n))).toBe(true);
  });
});

it("ends the timeline where the engine does: with the last clip or the last layer that has a duration of its own", async () => {
  const length = async (layers: object[]) => {
    const t = new FakeTransport();
    t.responder = (m) =>
      m.method === "initialize"
        ? initResult(m.id!, ENGINE_CONTRACT)
        : toolResult(m.id!, { contract: ENGINE_CONTRACT, revision: 1, head_revision: 1, state_hash: "h", media: [], branches: [], state: { canvas: { width: 1920, height: 1080 }, layers, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] } } });
    return sequenceDuration((await new EngineClient(t, "/ws").openProject("film.toma")).sequence);
  };
  expect(await length([{ id: "a", start: "1/2", duration: "3" }, { id: "b", duration: "1" }])).toBe(105);
  expect(await length([{ id: "a", start: "1/60", duration: "1" }])).toBe(31);
  expect(await length([{ id: "a", start: "9" }, { id: "b", motion: { start: "0", duration: "9" } }, { id: "c" }])).toBe(0);
});

it("writes a drag's pictures over in turn: however much is selected, there are no more files", async () => {
  const written: string[] = [];
  const spawn = async () => {
    const t = new FakeTransport();
    t.responder = (m) => {
      if (m.method === "initialize") return initResult(m.id!, ENGINE_CONTRACT);
      if (m.method === "tools/list") return { jsonrpc: "2.0", id: m.id, result: { tools: [{ name: "render_png", inputSchema: { properties: { only: {}, without: {} } } }] } };
      const { name, arguments: args } = m.params as { name: string; arguments: { output: string } };
      if (name === "layer_inspect") return toolResult(m.id!, { items: [{ clip: "over" }, { layer: "t" }] });
      written.push(args.output);
      return toolResult(m.id!, { region: { x0: 1, y0: 2, x1: 3, y1: 4 } });
    };
    return t;
  };
  const disk = { folder: ".p/run", files: [] as PreviewFile[], remove: async () => {}, bytes: async () => 10, free: async () => null };
  const client = new EngineClient(transport([]), "/ws", { exportEngine: spawn, previewFolder: async () => disk, mediaUrl: (abs) => `asset://${abs}` });
  await client.openProject("film.toma");
  const seen = new Set<string>();
  for (let frame = 0; frame < 30; frame++) {
    const { rest, runs } = (await client.frameParts("film.toma", ["t"], frame))!;
    [rest, ...runs.map((r) => r.url)].forEach((u) => seen.add(u));
  }
  // A picture has an address of its own, so an old one is never shown for it; the files are the same few.
  expect(seen.size).toBe(90);
  expect(written).toHaveLength(90);
  expect(new Set(written).size).toBe(6);
});
