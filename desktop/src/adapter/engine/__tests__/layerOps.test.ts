import { expect, it } from "vitest";
import { layerOps, type RawLayer } from "../layerOps";

const FPS = { n: 30n, d: 1n };
const word: RawLayer = { id: "w", kind: "text", x: 100, y: 200, size_px: 124, tracking_px: 2, motion: { start: "79/75", duration: "1/3" } };
const card: RawLayer = { id: "c", kind: "vector", x: 10, y: 20, scale: 0.5, start: "2", duration: "5", keyframes: [{ property: "position", keys: [{ at: "0", value: { x: -90, y: 20 }, ease: "linear" }, { at: "1", value: { x: 10, y: 20 }, ease: "spring" }] }] };

it("sends only what changes, in the engine's units", () => {
  expect(layerOps({ id: "w", patch: { words: "Hi", color: "#112233", size: 90.0004, opacity: 42 } }, word, FPS)).toEqual([{ op: "update_text", id: "w", opacity: 0.42, text: "Hi", color: "#112233", size_px: 90 }]);
  expect(layerOps({ id: "c", patch: { opacity: 30 } }, card, FPS)).toEqual([{ op: "update_vector", id: "c", opacity: 0.3 }]);
  expect(() => layerOps({ id: "x", patch: {} }, undefined, FPS)).toThrow("isn't in the project any more");
});

it("moves and grows a layer with its position keyframes", () => {
  expect(layerOps({ id: "c", patch: { x: 30 } }, card, FPS)).toEqual([
    { op: "update_vector", id: "c", x: 30 },
    { op: "set_keyframes", layer: "c", property: "position", keys: [{ at: "0", value: { x: -70, y: 20 }, ease: "linear" }, { at: "1", value: { x: 30, y: 20 }, ease: "spring" }] },
  ]);
  // Twice as big about the frame's corner: the way it comes in is twice as long.
  expect(layerOps({ id: "c", patch: { grow: 2, x: 20, y: 40 } }, card, FPS)).toEqual([
    { op: "update_vector", id: "c", x: 20, y: 40, scale: 1 },
    { op: "set_keyframes", layer: "c", property: "position", keys: [{ at: "0", value: { x: -180, y: 40 }, ease: "linear" }, { at: "1", value: { x: 20, y: 40 }, ease: "spring" }] },
  ]);
  expect(layerOps({ id: "w", patch: { grow: 0.5, x: 50, y: 100 } }, word, FPS)).toEqual([{ op: "update_text", id: "w", x: 50, y: 100, size_px: 62, tracking_px: 1 }]);
});

it("scales about the middle with one key, and takes it away at 100 %", () => {
  expect(layerOps({ id: "c", patch: { scale: 100 } }, card, FPS)).toEqual([{ op: "set_keyframes", layer: "c", property: "scale", keys: [{ at: "0", value: 2, ease: "linear" }] }]);
  expect(layerOps({ id: "w", patch: { scale: 100 } }, { ...word, keyframes: [{ property: "scale", keys: [{ at: "0", value: 2 }] }] }, FPS)).toEqual([{ op: "clear_keyframes", layer: "w", property: "scale" }]);
  expect(layerOps({ id: "w", patch: { scale: 100 } }, word, FPS)).toEqual([]);
});

it("changes times exactly: a move keeps the length, a trim the other end", () => {
  expect(layerOps({ id: "w", patch: { shift: 30 } }, word, FPS)).toEqual([{ op: "set_layer", layer: "w", start: "154/75" }]);
  expect(layerOps({ id: "c", patch: { start: 90 } }, card, FPS)).toEqual([{ op: "set_layer", layer: "c", start: "3", duration: "4" }]);
  expect(layerOps({ id: "c", patch: { end: 90 } }, card, FPS)).toEqual([{ op: "set_layer", layer: "c", duration: "1" }]);
  // No end of its own: a later start leaves it that way.
  expect(layerOps({ id: "o", patch: { start: 30 } }, { id: "o", kind: "text" }, FPS)).toEqual([{ op: "set_layer", layer: "o", start: "1" }]);
});
