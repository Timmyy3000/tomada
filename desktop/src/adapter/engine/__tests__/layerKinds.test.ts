import { expect, it } from "vitest";
import { groupsOf, whatIs } from "../../../domain/layers";
import { workOf } from "../../../domain/agentWork";
import type { Sequence } from "../../../domain/types";
import { changesTo, filledReason, groupChange, type LayerAct } from "../../../domain/layerEdits";
import { momentSays } from "../../../domain/moments";
import { layerOps, type RawLayer } from "../layerOps";
import { layerGroupsOf, layersOf, momentsOf, toEngineOps } from "../mapping";

const FPS = { n: 30n, d: 1n };
const scene = { kind: "scene", id: "product", start: "1", duration: "4", scene: { camera: { fov: 30 }, parts: { cup: { profile: [[0, 0]], color: "#f3efe6" }, the_box: { shape: "box" }, title: { word: "New" }, phone: { model: "ab" } } } };
const sparks = { kind: "vector", id: "burst", svg: "ee", x: 0, y: 0, scale: 1, opacity: 1, start: "3", duration: "2", blend: "add", effects: [{ id: "burst", effect: "sparks", params: { color: "#ffaa00" } }] };
const one = (raw: object) => layersOf([raw], FPS, 300)[0]!;

it("names what a layer is, also one this version doesn't know", () => {
  expect(one(scene)).toMatchObject({ kind: "scene", what: "3D scene", start: 30, end: 150, opacity: 100, parts: [{ name: "Cup", what: "Shape" }, { name: "The box", what: "Box" }, { name: "Title", what: "“New”" }, { name: "Phone", what: "Model" }] });
  expect(one(sparks)).toMatchObject({ kind: "vector", what: "Effect", blend: "add", effects: [{ name: "Sparks" }] });
  expect(one({ kind: "plot", id: "curve", start: "0", plot: { fn: "x^2" } })).toMatchObject({ kind: "other", what: "Graph" });
  expect(one({ kind: "paper_fold", id: "x-1" })).toMatchObject({ kind: "other", what: "Paper fold", open: true });
  // A drawing with a filter on it, and one with two effects, stay graphics; a title has no kind.
  expect(whatIs(one({ ...sparks, effects: [{ id: "burst", effect: "glow" }] }))).toBe("Graphic");
  expect(whatIs(one({ ...sparks, effects: [{ id: "light", effect: "sparks" }] }))).toBe("Graphic");
  expect(whatIs(one({ id: "t", text: "Hi" }))).toBe("Text");
});

it("sees that what is inside changed", () => {
  const blue = { ...scene, scene: { ...scene.scene, parts: { ...scene.scene.parts, cup: { profile: [[0, 0]], color: "#0000ff" } } } };
  expect(one(blue).inside).not.toBe(one(scene).inside);
  expect(one({ kind: "plot", id: "c", fn: "x" }).inside).not.toBe(one({ kind: "plot", id: "c", fn: "x^2" }).inside);
  // Moved in time it is the same thing.
  expect(one({ kind: "plot", id: "c", fn: "x", start: "2" }).inside).toBe(one({ kind: "plot", id: "c", fn: "x" }).inside);
});

it("changes one that fills the picture only through its keys", () => {
  const raw = scene as unknown as RawLayer;
  expect(layerOps({ id: "product", patch: { x: 20, y: 5, grow: 2 } }, raw, FPS)).toEqual([]);
  expect(layerOps({ id: "product", patch: { opacity: 40 } }, raw, FPS)).toEqual([{ op: "set_keyframes", layer: "product", property: "opacity", keys: [{ at: "0", value: 0.4, ease: "linear" }] }]);
  const faded = { ...scene, keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0.4 }] }] };
  expect(one(faded)).toMatchObject({ opacity: 40 });
  expect(one(faded).keys).toBeUndefined();
  expect(layerOps({ id: "product", patch: { opacity: 100 } }, faded as unknown as RawLayer, FPS)).toEqual([{ op: "clear_keyframes", layer: "product", property: "opacity" }]);
  expect(layerOps({ id: "product", patch: { shift: 30 } }, raw, FPS)).toEqual([{ op: "set_layer", layer: "product", start: "2" }]);
  expect(filledReason(groupsOf([one(scene)], 30)[0]!)).toMatch(/fills the picture/);
  expect(filledReason(groupsOf([one(sparks)], 30)[0]!)).toBeNull();
});

it("sets how a layer lies on what is below, once", () => {
  expect(layerOps({ id: "burst", patch: { blend: "screen" } }, sparks as unknown as RawLayer, FPS)).toEqual([{ op: "set_layer", layer: "burst", blend: "screen" }]);
  expect(layerOps({ id: "burst", patch: { blend: "add" } }, sparks as unknown as RawLayer, FPS)).toEqual([]);
});

it("reads moments, and what hangs on them", () => {
  const word = { word: { text: "go", clip: "v", edge: "start" as const } };
  const got = momentsOf([{ id: "late", at: "4" }, { id: "boom", at: "2", follows: word }, { id: "gone", at: "3", follows: { cut: { clip: "x", edge: "end" } }, lost: true, waits_for: ["ff"] }], FPS, (c) => (c === "v" ? "voice.wav" : undefined));
  expect(got.map((m) => [m.id, m.at])).toEqual([["boom", 60], ["gone", 90], ["late", 120]]);
  expect(got.map(momentSays)).toEqual(["boom: follows the word “go” in voice.wav", "“gone” has lost the end of a clip, so it stays here. Ask the chat to listen to the new file.", "late: a time in the film"]);
  const l = one({ kind: "text", id: "t", text: "Hi", start: "5/2", duration: "3", start_on: { moment: "boom", offset: "1/2" }, keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0 }, { at: "1/2", value: 1, on: { moment: "gone" } }] }, { property: "scale", keys: [{ at: "0", value: 1 }, { at: "1/2", value: 2, on: { moment: "gone" } }] }] });
  expect(l).toMatchObject({ startsOn: { moment: "boom", by: 15 }, tied: [{ at: 90, moment: "gone" }] });
  expect(l.tied).toHaveLength(1);
});

it("keeps a key on its moment when a trim moves it, at the new distance", () => {
  const raw: RawLayer = { id: "t", kind: "vector", x: 0, y: 0, scale: 1, start: "2", duration: "4", keyframes: [{ property: "opacity", keys: [{ at: "7/2", value: 1 }, { at: "4", value: 0, on: { moment: "boom", offset: "1/10" } }] }] };
  // Half a second shorter: it fades out by as much sooner.
  const ops = layerOps({ id: "t", patch: { end: 165, retime: { start: 60, end: 180, to: { start: 60, end: 165 }, pace: 1, out: [[165, 180]] } } }, raw, FPS);
  expect(ops.at(-1)).toMatchObject({ op: "set_keyframes", keys: [{ at: "3" }, { at: "7/2", on: { moment: "boom", offset: "-2/5" } }] });
  const moved = layerOps({ id: "t", patch: { x: 10 } }, { ...raw, keyframes: [{ property: "position", keys: [{ at: "0", value: { x: 0, y: 0 } }, { at: "1", value: { x: 5, y: 0 }, on: { moment: "boom" } }] }] }, FPS);
  expect(moved.at(-1)).toMatchObject({ op: "set_keyframes", keys: [{}, { at: "1", on: { moment: "boom" } }] });
});

/** What a hand's change to this one layer sends. */
const byHand = (raw: object, act: LayerAct) => changesTo(groupsOf([one(raw)], 30)[0]!, act).flatMap((c) => layerOps(c, raw as RawLayer, FPS));
const on = { moment: "boom" };

it("trims each lane of a scene or an effect as its own", () => {
  const lane = (param: string, value: unknown) => ({ property: "scene", param, keys: [{ at: "0", value: [0, 0, 0] }, { at: "4", value }] });
  const moving = { ...scene, keyframes: [lane("camera.eye", [0, 1, 5]), lane("cup.turn", [0, 180, 0])] };
  expect(byHand(moving, { do: "trim", edge: "end", by: -30 })).toMatchObject([
    { op: "set_layer", duration: "3" },
    { op: "set_keyframes", property: "scene", param: "camera.eye", keys: [{ at: "0" }, { at: "3", value: [0, 1, 5] }] },
    { op: "set_keyframes", property: "scene", param: "cup.turn", keys: [{ at: "0" }, { at: "3", value: [0, 180, 0] }] },
  ]);
  const busy = { ...sparks, keyframes: [{ property: "effect", effect: "burst", param: "count", keys: [{ at: "0", value: 1 }, { at: "2", value: 9 }] }] };
  expect(byHand(busy, { do: "trim", edge: "end", by: -15 }).at(-1)).toMatchObject({ property: "effect", effect: "burst", param: "count", keys: [{ at: "0" }, { at: "3/2" }] });
});

it("takes keys that hang on a moment along when a hand moves or trims the layer", () => {
  const fade = { id: "t", kind: "vector", x: 0, y: 0, scale: 1, opacity: 1, start: "2", duration: "4", keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0 }, { at: "1/2", value: 1, on }] }] };
  const later = { op: "set_keyframes", keys: [{ at: "0" }, { at: "1/2", on: { moment: "boom", offset: "1" } }] };
  expect(byHand(fade, { do: "shift", by: 30 })).toMatchObject([{ op: "set_layer", start: "3" }, later]);
  expect(byHand(fade, { do: "trim", edge: "start", by: 30 }).at(-1)).toMatchObject(later);
  // A value alone keeps the tie as it is.
  expect(layerOps({ id: "s", patch: { opacity: 40 } }, { ...(scene as unknown as RawLayer), keyframes: [{ property: "opacity", keys: [{ at: "1", value: 0.8, on }] }] }, FPS)).toEqual([{ op: "set_keyframes", layer: "s", property: "opacity", keys: [{ at: "1", value: 0.4, ease: "linear", on }] }]);
});

const film = (raws: object[], more: Partial<Sequence> = {}): Sequence => ({ fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" }, tracks: [], clips: [], layers: layersOf(raws, FPS, 900), ...more });

it("moves a group with what hangs on a word, and leaves alone what the engine takes along", () => {
  const text = (id: string, moment: string, group?: string) => ({ id, kind: "text", text: id, x: 0, y: 0, start: "1", duration: "2", start_on: { moment }, ...(group ? { group } : {}) });
  const raws = [text("a", "word", "g"), text("b", "beat", "g"), text("c", "shared", "g"), text("d", "shared")];
  const layerGroups = layerGroupsOf([{ group: "g" }], FPS);
  const seq = film(raws, { layerGroups, layers: layersOf(raws, FPS, 900, layerGroups), moments: [{ id: "word", at: 30, follows: "the word “go”" }, { id: "beat", at: 30 }, { id: "shared", at: 30 }] });
  const ops = toEngineOps({ type: "layers", ids: ["a", "b", "c"], group: "g", act: { do: "shift", by: 30 } }, { seq, fps: FPS, state: { layers: raws } } as unknown as Parameters<typeof toEngineOps>[1], {} as never);
  expect(ops).toEqual([{ op: "move_group", group: "g", delta_frames: 30 }, { op: "set_layer", layer: "a", start: "2" }, { op: "set_layer", layer: "c", start: "2" }]);
});

it("refuses a place typed for a group with a scene in it", () => {
  const raws = [{ kind: "text", id: "a", text: "Hi", x: 500, y: 400, start: "0", duration: "2", group: "g" }, { ...scene, group: "g" }];
  expect(() => groupChange(film(raws), "g", { do: "place", x: 100 })).toThrow(/3D scene in it, which fills the picture/);
  expect(groupChange(film(raws), "g", { do: "shift", by: 10 })).toEqual({ by: 10 });
});

it("shows an agent's work on what is in a scene, and says what became of a moment", () => {
  const turn = (to: number) => film([{ ...scene, keyframes: [{ property: "scene", param: "cup.turn", keys: [{ at: "0", value: [0, 0, 0] }, { at: "4", value: [0, to, 0] }] }] }]);
  expect(workOf(turn(180), turn(360), [])?.says).toMatch(/Product/);
  const said = (a: Sequence["moments"], b: Sequence["moments"]) => workOf(film([scene], a ? { moments: a } : {}), film([scene], b ? { moments: b } : {}), [])?.says;
  expect([said(undefined, [{ id: "boom", at: 3 }]), said([{ id: "boom", at: 3 }], [{ id: "boom", at: 9 }]), said([{ id: "boom", at: 3 }], undefined)]).toEqual([expect.stringMatching(/named a moment/), expect.stringMatching(/moved a moment/), expect.stringMatching(/took out a moment/)]);
});

it("opens a film with values of a shape it doesn't know", () => {
  for (const raw of [{ ...scene, scene: { parts: { a: null, b: { shape: { box: 1 } } } } }, { ...sparks, effects: [{ id: "x" }] }, { id: "k", kind: null, text: "Hi" }, { ...scene, scene: null }, { ...sparks, blend: "soft_light" }]) expect(() => one(raw)).not.toThrow();
  expect(momentsOf([{ id: "a", at: "1", follows: "beat" }, { id: "b" }] as never, FPS, () => undefined)).toEqual([{ id: "a", at: 30 }]);
});
