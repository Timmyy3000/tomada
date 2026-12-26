import { expect, it } from "vitest";
import { changesIn, layersAfter } from "../../../domain/layerEdits";
import type { PartSet } from "../../../domain/layers";
import type { Sequence } from "../../../domain/types";
import { layerOps } from "../layerOps";
import { layersOf } from "../mapping";

const FPS = { n: 30n, d: 1n };
const [A, B] = ["a".repeat(64), "b".repeat(64)];
const raw = { id: "ad", kind: "scene", start: "0", duration: "4", scene: { parts: { screen: { shape: "box", video: { media: A, from: "3/2" } }, phone: { model: B }, gone: null } } };

it("changes only what a hand changed of a thing in a scene, and shows it so before it is saved", () => {
  const layers = layersOf([raw], FPS, 120);
  const seq = { fps: 30, layers, clips: [], tracks: [] } as unknown as Sequence;
  const set = (part: string, to: PartSet) => {
    const act = { do: "part", part, set: to } as const;
    const [change] = changesIn(seq, ["ad"], act);
    return [layerOps(change!, raw as never, FPS), layersAfter(seq, ["ad"], act)[0]!.parts!.find((p) => p.id === part)] as const;
  };
  expect(layers[0]!.parts).toMatchObject([{ id: "screen", video: A, from: 1.5, covered: true, color: "#dadada" }, { id: "phone", model: B, what: "Model" }, { id: "gone", what: "Shape" }]);
  expect(layers[0]!.parts![1]!.color).toBeUndefined();
  const op = (part: string, now: object) => [{ op: "set_scene", layer: "ad", scene: { parts: { [part]: now } } }];
  expect(set("screen", { video: B })).toEqual([op("screen", { video: { media: B } }), expect.objectContaining({ video: B, from: 1.5 })]);
  expect(set("screen", { video: B, again: true })).toEqual([op("screen", { video: { media: B, from: null } }), expect.objectContaining({ video: B, from: 0 })]);
  expect(set("screen", { color: "#112233" })[0]).toEqual(op("screen", { color: "#112233" }));
  expect(set("phone", { material: "Body", color: "#112233" })).toEqual([op("phone", { materials: { Body: { color: "#112233" } } }), expect.objectContaining({ painted: { Body: "#112233" } })]);
});
