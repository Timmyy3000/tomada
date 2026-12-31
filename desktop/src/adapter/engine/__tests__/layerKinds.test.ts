import { expect, it } from "vitest";
import { groupsOf, whatIs } from "../../../domain/layers";
import { workOf } from "../../../domain/agentWork";
import type { Sequence } from "../../../domain/types";
import { changesTo, filledReason, groupChange, type LayerAct } from "../../../domain/layerEdits";
import { carried, momentSays } from "../../../domain/moments";
import { layerOps, type RawLayer } from "../layerOps";
import { layerGroupsOf, layersOf, momentsOf, toEngineOps } from "../mapping";

const FPS = { n: 30n, d: 1n };
const scene = { kind: "scene", id: "product", start: "1", duration: "4", scene: { camera: { fov: 30 }, parts: { cup: { profile: [[0, 0]], color: "#f3efe6" }, the_box: { shape: "box" }, title: { word: "New" }, phone: { model: "ab" } } } };
const sparks = { kind: "vector", id: "burst", svg: "ee", x: 0, y: 0, scale: 1, opacity: 1, start: "3", duration: "2", blend: "add", effects: [{ id: "burst", effect: "sparks", params: { color: "#ffaa00" } }] };
const one = (raw: object) => layersOf([raw], FPS, 300)[0]!;

it("names what a layer is, also one this version doesn't know", () => {
  expect(one(scene)).toMatchObject({ kind: "scene", what: "3D scene", start: 30, end: 150, opacity: 100, parts: [{ name: "Cup", what: "Shape" }, { name: "The box", what: "Box" }, { name: "Title", what: "“New”" }, { name: "Phone", what: "Model" }] });
  expect(one(sparks)).toMatchObject({ kind: "vector", what: "Effect", blend: "add", effects: [{ name: "Sparks" }] });
  expect(one({ kind: "plot", id: "curve", start: "0", plot: { fn: "x^2" } })).toMatchObject({ kind: "other", what: "Plot" });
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

it("keeps the colour keys of a text whatever a hand changes in it", () => {
  const keys = [{ at: "0", value: "#ff0000", ease: "smooth" }, { at: "2", value: "#0000FF", on }];
  const text = { id: "t", kind: "text", text: "Hi", color: "#ffffff", x: 0, y: 0, start: "1", duration: "4", keyframes: [{ property: "color", keys }] };
  // It is told as animated, with the colour it settles in, not the one that isn't used.
  expect(one(text)).toMatchObject({ color: "#0000FF", colors: ["#ff0000", "#0000FF"], keys: { color: [30, 90] }, animation: [{ at: 30, what: "Colour, 2 keyframes" }], moves: [[30, 90]] });
  expect(byHand(text, { do: "words", words: "Hello" })).toEqual([{ op: "update_text", id: "t", text: "Hello" }]);
  expect(byHand(text, { do: "color", color: "#00ff00" })).toEqual([]);
  expect(layerOps({ id: "t", patch: { color: "#00ff00" } }, text as RawLayer, FPS)).toEqual([]);
  // Trimmed, they go along; the values stay as they are.
  expect(byHand(text, { do: "trim", edge: "end", by: -90 }).at(-1)).toMatchObject({ op: "set_keyframes", layer: "t", property: "color", keys: [{ at: "0", value: "#ff0000" }, { at: "1", value: "#0000FF", on: { moment: "boom", offset: "-1" } }] });
  // Of a word in two states, the first with keys: it begins red, and is blue when the white one follows.
  const later = { ...text, id: "hi-2", start: "5", duration: "2", keyframes: [] };
  expect(groupsOf([one({ ...text, id: "hi-1" }), one(later)], 30)[0]!.colors).toEqual([{ at: 30, color: "#ff0000", until: "#0000FF" }, { at: 150, color: "#ffffff" }]);
  const plain = (id: string, start: string, color: string) => ({ ...text, id, start, duration: "1", color, keyframes: [] });
  const reddens = { ...text, id: "hi-2", start: "1", duration: "4", keyframes: [{ property: "color", keys: [{ at: "0", value: "#ffffff" }, { at: "1", value: "#ff0000" }] }] };
  expect(groupsOf([plain("hi-1", "0", "#ffffff"), reddens, plain("hi-3", "5", "#0000ff")].map(one), 30)[0]!.colors).toEqual([{ at: 0, color: "#ffffff", until: "#ff0000" }, { at: 150, color: "#0000ff" }]);
  // New colours in the keys, or the first of them, are a change of those, not of all of it.
  const other = { ...text, keyframes: [{ property: "color", keys: [keys[0]!, { ...keys[1]!, value: "#00ff00" }] }] };
  expect(workOf(film([text]), film([other]), [])?.marks.get("t")).toEqual({ keys: [0, 60] });
  expect(workOf(film([{ ...text, keyframes: [] }]), film([text]), [])?.marks.get("t")).toEqual({ keys: [0, 60] });
  // One key is a colour like any other: it is what a new one is put in.
  const fixed = { ...text, keyframes: [{ property: "color", keys: keys.slice(0, 1) }] };
  expect(one(fixed)).toMatchObject({ color: "#ff0000" });
  expect(one(fixed).keys?.color ?? one(fixed).colors).toBeUndefined();
  expect(byHand(fixed, { do: "color", color: "#00ff00" })).toEqual([{ op: "set_keyframes", layer: "t", property: "color", keys: [{ at: "0", value: "#00ff00", ease: "smooth" }] }]);
  expect(byHand(fixed, { do: "color", color: "#ff0000" })).toEqual([]);
});

it("says that the fill and stroke of a drawing and its parts change", () => {
  const lane = (property: string, at: string) => ({ property, keys: [{ at, value: "#ff0000" }, { at: "2", value: "#0000ff" }] });
  const drawing = { id: "d", kind: "vector", x: 0, y: 0, start: "1", duration: "4", keyframes: [lane("fill", "0")], figure: { parts: { arm: { keyframes: [lane("stroke", "1")] } } } };
  expect(one(drawing).animation).toEqual([{ at: 30, what: "Fill, 2 keyframes" }, { at: 60, what: "Arm stroke, 2 keyframes" }]);
  const ops = byHand(drawing, { do: "trim", edge: "end", by: -90 });
  expect(ops).toMatchObject([{ op: "set_layer" }, { op: "set_keyframes", property: "fill" }, { op: "set_keyframes", property: "stroke", part: "arm" }]);
});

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

it("keeps a key on its word while what moves all the time is squeezed to fit", () => {
  const turn = (param: string, keys: object[]) => ({ property: "scene", param, keys });
  const raw = { ...scene, keyframes: [turn("light.turn", [{ at: "0", value: -40 }, { at: "4", value: 40 }]), turn("cup.turn", [{ at: "0", value: 0 }, { at: "1", value: 180, on }, { at: "2", value: 0 }])] };
  const [, light, cup] = byHand(raw, { do: "trim", edge: "end", by: -15 });
  expect(light).toMatchObject({ param: "light.turn", keys: [{ at: "0" }, { at: "7/2" }] });
  expect(cup).toMatchObject({ param: "cup.turn", keys: [{ at: "0" }, { at: "1", on }, { at: "7/4" }] });
  // Cut off before the word, it can't stay there.
  const short = byHand(raw, { do: "trim", edge: "end", by: -105 }).at(-1) as { keys: { at: string }[] };
  expect(short.keys[1]!.at).toBe("1/8");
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

it("moves only a moment that is still there and follows nothing", () => {
  const move = (moments: Sequence["moments"]) => () => toEngineOps({ type: "moveMoments", ids: ["boom"], at: 45 }, ctxOf([], [], moments ? { moments } : {}), plan());
  expect(move([{ id: "boom", at: 30 }])()).toEqual([{ op: "set_moment", id: "boom", at: "3/2" }]);
  expect(move([{ id: "boom", at: 30, follows: "the word “go”" }])).toThrow(/^“boom” follows the word “go” now/);
  expect(move(undefined)).toThrow(/isn’t in the project any more/);
});

it("opens a film with values of a shape it doesn't know", () => {
  for (const raw of [{ ...scene, scene: { parts: { a: null, b: { shape: { box: 1 } } } } }, { ...sparks, effects: [{ id: "x" }] }, { id: "k", kind: null, text: "Hi" }, { ...scene, scene: null }, { ...sparks, blend: "soft_light" }, { ...sparks, effects: [null] }, { ...scene, keyframes: [{ keys: [] }, { property: "scene", param: { a: 1 }, keys: [{ at: "0" }, { at: "1" }] }] }]) expect(() => one(raw)).not.toThrow();
  expect(momentsOf([{ id: "a", at: "1", follows: "beat" }, { id: "b" }, { id: "c", at: null }, { id: "a", at: "1", follows: { word: null } }] as never, FPS, () => undefined)).toEqual([{ id: "a", at: 30, follows: expect.stringMatching(/doesn’t know/) }, { id: "a", at: 30, follows: expect.stringMatching(/doesn’t know/) }]);
});

const ctxOf = (raws: object[], groups: Parameters<typeof layerGroupsOf>[0], more: Partial<Sequence>) => {
  const layerGroups = layerGroupsOf(groups, FPS);
  return { seq: film(raws, { layerGroups, layers: layersOf(raws, FPS, 900, layerGroups), ...more }), fps: FPS, groupsClips: true, clips: new Map([["voice", { id: "voice", start: "0", duration: "9", source_in: "0", stream: "audio", track: 0 }]]), state: { layers: raws, layer_groups: groups } } as unknown as Parameters<typeof toEngineOps>[1];
};
const plan = () => ({ taken: new Set<string>(), local: new Map(), pictureFor: new Map(), rows: new Map() });
const voice = (group?: string) => ({ id: "voice", trackId: "A1", start: 0, duration: 270, sourceIn: 0, ...(group ? { group } : {}) }) as unknown as Sequence["clips"][number];
const said = [{ id: "boom", at: 60, follows: "the word “go”", clip: "voice" }];
it("keeps an end that hangs on a moment there, also when all of the layer is moved", () => {
  const raw = { id: "t", kind: "text", text: "Hi", x: 0, y: 0, start: "1", duration: "3", end_on: { moment: "boom", offset: "-1/2" } };
  const l = one(raw);
  expect(l).toMatchObject({ start: 30, end: 120, endsOn: { moment: "boom", by: -15 } });
  expect(l.startsOn).toBeUndefined();
  const ops = (patch: object, of: object = raw) => layerOps({ id: "t", patch }, of as never, FPS);
  // With the start alone the engine would only draw it out.
  expect(ops({ shift: 30 })).toEqual([{ op: "set_layer", layer: "t", start: "2", duration: "3" }]);
  expect(ops({ shift: 30 }, { ...raw, end_on: undefined })).toEqual([{ op: "set_layer", layer: "t", start: "2" }]);
  expect(ops({ end: 90 })).toEqual([{ op: "set_layer", layer: "t", duration: "2" }]);
  expect(ops({ start: 60 })).toEqual([{ op: "set_layer", layer: "t", start: "2", duration: "2" }]);
});

it("takes along with a moment only the edge that hangs on it", () => {
  const at = (more: object) => ({ ...one({ id: "t", kind: "text", text: "Hi", x: 0, y: 0, start: "1", duration: "3" }), ...more });
  const to = (more: object, moved: number, by: number) => { const l = carried(at(more), ["boom"], moved, by); return [l.start, l.end]; };
  const [start, end, other] = [{ startsOn: { moment: "boom", by: 0 } }, { endsOn: { moment: "boom", by: 0 } }, { endsOn: { moment: "else", by: 0 } }];
  expect([to({}, 60, 30), to(start, 60, 30), to(end, 150, 30), to({ ...start, ...other }, 60, 30)]).toEqual([[30, 120], [60, 150], [30, 150], [60, 120]]);
  // Before its start it keeps its length, and comes back from there to where it hangs.
  expect(to(end, 20, -100)).toEqual([30, 120]);
  expect(to(end, 75, 55)).toEqual([30, 75]);
});

it("calls a drawing a character only where something in it is jointed, posed or changes its shape", () => {
  const of = (figure: object) => one({ id: "wave-curve", kind: "vector", x: 0, y: 0, start: "1", duration: "3", figure }).what;
  const keys = [{ at: "0", value: 0 }, { at: "1", value: 1 }];
  // The curve of a graph, which only draws itself.
  expect(of({ parts: { line: { keyframes: [{ property: "trim", keys }] } } })).toBeUndefined();
  expect([of({ poses: { up: {} } }), of({ parts: { arm: { pivot: [1, 2] } } }), of({ parts: { mouth: { shapes: { o: "M0 0" } } } }), of({ parts: { arm: { keyframes: [{ property: "rotation", keys }] } } })]).toEqual(Array(4).fill("Character"));
});

it("sees when a colour key of a drawing changes", () => {
  const drawing = (value: string) => one({ id: "d", kind: "vector", x: 0, y: 0, start: "1", duration: "3", keyframes: [{ property: "fill", keys: [{ at: "0", value }] }] });
  expect(drawing("#0000ff").what).toBeUndefined();
  expect(drawing("#0000ff").inside).not.toBe(drawing("#00ff00").inside);
});

const headline = (group?: string) => ({ id: "t", kind: "text", text: "Hi", x: 0, y: 0, start: "2", duration: "3", start_on: on, ...(group ? { group } : {}), keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0 }, { at: "1/2", value: 1, on: { moment: "boom", offset: "1/2" } }] }] });

it("leaves the distance alone where the clip of the moment moves as far in the same edit", () => {
  const ctx = ctxOf([headline()], [], { clips: [voice()], moments: said });
  const shift = { type: "layers" as const, ids: ["t"], act: { do: "shift" as const, by: 30 } };
  const both = toEngineOps({ type: "batch", ops: [{ type: "move", clipIds: ["voice"], delta: 30 }, shift] }, ctx, plan());
  expect(both.filter((o) => o.op === "set_keyframes")).toEqual([]);
  // The layer alone, or a clip that goes elsewhere: at the new distance.
  expect(toEngineOps(shift, ctx, plan()).at(-1)).toMatchObject({ op: "set_keyframes", keys: [{}, { on: { offset: "3/2" } }] });
  expect(toEngineOps({ type: "batch", ops: [{ type: "move", clipIds: ["voice"], delta: 60 }, shift] }, ctx, plan()).at(-1)).toMatchObject({ op: "set_keyframes", keys: [{}, { on: { offset: "3/2" } }] });
});

it("moves a group with clips, its own keys too, and only once when it goes round others", () => {
  const groups = [{ group: "g", keyframes: [{ property: "opacity" as const, keys: [{ at: "2", value: 0, on }, { at: "3", value: 1 }] }] }];
  const own = { op: "set_group", group: "g", keyframes: [{ property: "opacity", keys: [{ at: "3", value: 0, on: { moment: "boom", offset: "1" } }, { at: "4", value: 1 }] }] };
  const outside = ctxOf([headline("g")], groups, { clips: [voice()], moments: said });
  const moved = [{ op: "move_group", group: "g", delta_frames: 30 }, { op: "set_layer", layer: "t", start: "3" }, { op: "set_keyframes", layer: "t" }, own];
  expect(toEngineOps({ type: "moveGroup", path: "g", delta: 30 }, outside, plan())).toMatchObject(moved);
  const round = toEngineOps({ type: "batch", ops: [{ type: "moveGroup", path: "g", delta: 900 }, { type: "moveGroup", path: "g", delta: -870 }] }, outside, plan());
  expect(round).toMatchObject([{ op: "move_group", delta_frames: 900 }, { op: "move_group", delta_frames: -870 }, ...moved.slice(1)]);
  // The voice is in it: the word goes along, and all that hangs on it.
  expect(toEngineOps({ type: "moveGroup", path: "g", delta: 30 }, ctxOf([headline("g")], groups, { clips: [voice("g")], moments: said }), plan())).toEqual([{ op: "move_group", group: "g", delta_frames: 30 }]);
});

it("trims a group's start with the keys that hang on a moment", () => {
  const ctx = ctxOf([headline("g")], [{ group: "g" }], { moments: said });
  expect(toEngineOps({ type: "layers", ids: ["t"], group: "g", act: { do: "trim", edge: "start", by: 30 } }, ctx, plan())).toMatchObject([{ op: "trim_group", edge: "start", to: "3" }, { op: "set_keyframes", keys: [{ at: "0" }, { at: "1/2", on: { offset: "3/2" } }] }]);
});

it("counts from the film's start for a layer that can go no further", () => {
  const raw: RawLayer = { id: "t", kind: "vector", x: 0, y: 0, scale: 1, start: "41/100", duration: "3", keyframes: [{ property: "opacity", keys: [{ at: "1", value: 1, on }] }] };
  expect(layerOps({ id: "t", patch: { shift: -13 } }, raw, FPS)).toMatchObject([{ op: "set_layer", start: "0" }, { op: "set_keyframes", keys: [{ at: "1", on: { offset: "-41/100" } }] }]);
});

it("knows a character, and tells the keys of its parts from its own", () => {
  const keys = (value: unknown) => [{ at: "0", value: 1 }, { at: "2", value }];
  const pip = {
    kind: "vector", id: "pip", svg: "e", x: 860, y: 500, scale: 1.5, opacity: 1, start: "0", duration: "6",
    figure: {
      poses: { up: {}, out: {} },
      keyframes: [{ property: "pose", keys: keys("up") }],
      parts: { eyes: { keyframes: [{ property: "scale", keys: keys({ x: 1, y: 0.1 }) }] }, hat: { keyframes: [{ property: "opacity", keys: [{ at: "0", value: 0.2 }] }] }, mouth: { keyframes: [{ property: "shape", keys: [{ at: "1", value: "open", on }, { at: "2", value: "rest" }] }] } },
    },
  };
  const l = one(pip);
  expect(l).toMatchObject({ kind: "vector", what: "Character", scale: 150, opacity: 100, parts: [{ name: "Up" }, { name: "Out" }] });
  expect(l.keys).toBeUndefined();
  expect(l.animation!.map((a) => a.what)).toEqual(["Pose, 2 keyframes", "Eyes scale, 2 keyframes", "Mouth shape, 2 keyframes"]);
  // Bigger by hand is the whole of it, and the eyes go on blinking as they did.
  expect(byHand(pip, { do: "scale", to: 200 }).map((o) => o.op === "set_keyframes" && [o.property, o.part])).toEqual([["scale", undefined]]);
  // A syllable that hangs on a word goes along, and no other part is written anew.
  expect(l.tied).toEqual([{ at: 30, moment: "boom" }]);
  expect(byHand(pip, { do: "shift", by: 30 })).toMatchObject([{ op: "set_layer", start: "1" }, { op: "set_keyframes", property: "shape", part: "mouth", keys: [{ at: "1", on: { offset: "1" } }, { at: "2" }] }]);
  expect(one({ ...pip, figure: { poses: { up: {} } } }).inside).not.toBe(l.inside);
});
