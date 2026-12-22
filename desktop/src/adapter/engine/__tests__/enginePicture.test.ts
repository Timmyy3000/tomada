import { expect, it, vi } from "vitest";
import { ENGINE_CONTRACT, EngineClient } from "../engineClient";
import { sequenceDuration } from "../../../domain/edits";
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
  const client = new EngineClient(transport(edits!), "/ws", { exportEngine: spawn, previewFolder: async () => ({ folder: ".p/run", files: ["old.mp4", "f.png"] }), mediaUrl: (abs) => `asset://${abs}` });
  expect(client.enginePicture("film.toma")).toBeNull();
  await client.openProject("film.toma");
  const picture = client.enginePicture("film.toma")!;
  expect(picture.state).toEqual(state);
  expect(spawn).not.toHaveBeenCalled();

  const signal = new AbortController().signal;
  expect(await picture.frame(12, "f", signal)).toBe("asset:///ws/.p/run/f.png");
  expect(await picture.stretch(60, 120, "s", signal)).toBe("asset:///ws/.p/run/s.mp4");
  expect(await picture.stretch(60, 120, "s", signal)).toBe("asset:///ws/.p/run/s.mp4"); // drawn just now: the film was closed and opened
  expect(await picture.stretch(120, 180, "old", signal)).toBe("asset:///ws/.p/run/old.mp4"); // drawn by an earlier run
  expect(drawing).toEqual([
    { name: "render_png", args: { project: "film.toma", revision: 7, output: ".p/run/f.png", overwrite: true, frame: 12 } },
    { name: "render_range", args: { project: "film.toma", revision: 7, output: ".p/run/s.mp4", overwrite: true, start: "1001/500", end: "1001/250" } },
  ]);
  expect(edits!.map((c) => c.name)).toEqual(["project_status"]);
  expect(spawn).toHaveBeenCalledTimes(1);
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
