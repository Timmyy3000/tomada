import { describe, expect, it, vi } from "vitest";
import { missingOriginals } from "../../../features/export/exportMath";
import { EngineClient } from "../engineClient";
import { layersOf, mediaInLayers } from "../mapping";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const [INSIDE, OUTSIDE] = ["a".repeat(64), "b".repeat(64)];
const media = (hash: string, path: string) => ({ hash, name: path.split("/").at(-1), path, bytes: 1, video: { width: 320, height: 240, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } });
const scene = (hash: string) => ({ kind: "scene", id: "ad", start: "0", duration: "4", scene: { parts: { screen: { shape: "box", glow: 1, video: { media: hash, from: "0", start: "0", speed: "1", end: "hold" } }, cup: { model: "m" }, gone: null } } });

/** A film without a clip whose scene shows `hash`; outside its folder only what is `allowed` may be opened. */
async function open(hash: string, allowed = false, more: { timeline?: object; sequences?: object[]; layers?: object[] } = {}) {
  const t = new FakeTransport();
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    if (msg.params?.name !== "project_status") return undefined;
    return toolResult(msg.id!, {
      contract: "0", revision: 1, head_revision: 1, state_hash: "1",
      state: { canvas: { width: 1920, height: 1080 }, layers: more.layers ?? [scene(hash)], timeline: { frame_rate: "30", audio_rate: 48000, clips: [], ...more.timeline }, ...(more.sequences ? { sequences: more.sequences } : {}) },
      media: [media(INSIDE, "media/in.mp4"), media(OUTSIDE, "E:/films/out.mp4")],
      branches: [{ name: "main", tip: 1, can_undo: false, can_redo: false }],
    });
  };
  const client = new EngineClient(t, "C:/w", { mediaPresent: async () => true, now: () => 1, outsideMedia: async (_p, paths) => paths.map(() => ({ state: allowed ? "ready" : "ask", network: false })) } as ConstructorParameters<typeof EngineClient>[2]);
  await client.connect();
  return { t, client, project: await client.openProject("p.toma") };
}

it("draws nothing with a video from outside the folder in a 3D scene until the person has allowed it", async () => {
  expect((await open(OUTSIDE)).client.livePicture("p.toma")).toBeNull();
  expect((await open(OUTSIDE, true)).client.livePicture("p.toma")).not.toBeNull();
  expect((await open(INSIDE)).client.livePicture("p.toma")).not.toBeNull();
});

it("exports no film with such a video either, and starts nothing", async () => {
  const { t, client } = await open(OUTSIDE);
  await expect(client.exportVideo("p.toma")).rejects.toThrow(/^out\.mp4 can’t be exported/);
  expect(t.sent.some((m) => m.params?.name === "render_range")).toBe(false);
});

describe("a file that only a scene of the film uses", () => {
  const clip = (id: string, hash: string, more = {}) => ({ id, media: hash, stream: "video", track: 0, start: "0", source_in: "0", duration: "4", ...more });
  /** The film shows one scene, whose clip, matte or 3D scene is `hash`. */
  const film = (inside: object, on = {}) => ({ layers: [], timeline: { clips: [clip("shown", "sequence:one", on)] }, sequences: [{ id: "one", name: "One", ...inside }] });
  const uses: [string, (hash: string) => ReturnType<typeof film>][] = [
    ["its clip", (h) => film({ clips: [clip("c", h)] })],
    ["the matte on its clip", (h) => film({ clips: [clip("c", INSIDE, { mask: { matte: h } })] })],
    ["a 3D scene in it", (h) => film({ layers: [scene(h)] })],
    ["a matte on the clip that shows it", (h) => film({}, { mask: { matte: h } })],
  ];
  it.each(uses)("is neither drawn nor exported before it is allowed: %s", async (_what, made) => {
    const { t, client } = await open(OUTSIDE, false, made(OUTSIDE));
    for (const id of ["p.toma", ..._what.startsWith("a matte on the clip") ? [] : ["p.toma?scene=one"]]) {
      await client.openProject(id);
      expect(client.livePicture(id), id).toBeNull();
    }
    await expect(client.exportVideo("p.toma")).rejects.toThrow(/^out\.mp4 can’t be exported/);
    expect(t.sent.some((m) => ["render_range", "render_png"].includes(String(m.params?.name)))).toBe(false);
    expect((await open(INSIDE, false, made(INSIDE))).client.livePicture("p.toma")).not.toBeNull();
  });

  it("doesn't take a clip for a scene where there is none of that name", async () => {
    const { client } = await open(INSIDE, false, { layers: [], timeline: { clips: [clip("shown", "sequence:gone")] } });
    expect(client.livePicture("p.toma")).toBeNull();
  });

  it("is said to be missing where the film shows the scene, and is used", async () => {
    const { project } = await open(INSIDE, false, uses[0]![1](INSIDE));
    const gone = { ...project, media: project.media.map((m) => ({ ...m, status: "missing" as const })) };
    expect(missingOriginals(gone).map((m) => [m.name, m.ranges])).toEqual([["in.mp4", ["0:00 – 0:04"]]]);
    expect(project.sequence.scenes![0]!.uses).toEqual([INSIDE]);
  });
});

it("exports however long it takes: the engine's limit is for agents", async () => {
  const { t, client } = await open(INSIDE);
  void client.exportVideo("p.toma").catch(() => {});
  await vi.waitFor(() => expect(t.sent.some((m) => m.params?.name === "render_range")).toBe(true));
  expect(t.sent.find((m) => m.params?.name === "render_range")!.params).toMatchObject({ arguments: { minutes: 0 } });
});

it("says where a missing file is used when only a scene shows it", async () => {
  const { project } = await open(INSIDE);
  const gone = { ...project, media: project.media.map((m) => ({ ...m, status: "missing" as const })) };
  expect(missingOriginals(gone).map((m) => [m.name, m.ranges])).toEqual([["in.mp4", ["0:00 – 0:04"]]]);
});

it("knows which files a scene shows, whatever else is in it", () => {
  expect(mediaInLayers([scene(INSIDE), scene(OUTSIDE), scene(INSIDE), { kind: "text", id: "t" }, { kind: "scene", scene: null }, null])).toEqual([INSIDE, OUTSIDE]);
  expect(mediaInLayers(undefined)).toEqual([]);
  expect(layersOf([scene(INSIDE)], { n: 30n, d: 1n }, 120)[0]!.shows).toEqual([INSIDE]);
  expect(layersOf([{ ...scene(INSIDE), scene: { parts: { cup: { model: "m" } } } }], { n: 30n, d: 1n }, 120)[0]!.shows).toBeUndefined();
});
