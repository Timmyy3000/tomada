import { describe, expect, it } from "vitest";
import { changesIn } from "../../../domain/layerEdits";
import { layerOps, type RawLayer } from "../layerOps";
import { layersOf } from "../mapping";
import { parseTime } from "../time";

const FPS = { n: 30n, d: 1n };
const word: RawLayer = { id: "w", kind: "text", x: 100, y: 200, size_px: 124, tracking_px: 2, motion: { start: "79/75", duration: "1/3" } };
const card: RawLayer = { id: "c", kind: "vector", x: 10, y: 20, scale: 0.5, start: "2", duration: "5", keyframes: [{ property: "position", keys: [{ at: "0", value: { x: -90, y: 20 }, ease: "linear" }, { at: "1", value: { x: 10, y: 20 }, ease: "spring" }] }] };

it("sends only what changes, in the engine's units", () => {
  expect(layerOps({ id: "w", patch: { words: "Hi", color: "#112233", size: 90.0004, opacity: 42 } }, word, FPS)).toEqual([{ op: "update_text", id: "w", opacity: 0.42, text: "Hi", color: "#112233", size_px: 90 }]);
  expect(layerOps({ id: "c", patch: { opacity: 30 } }, card, FPS)).toEqual([{ op: "update_vector", id: "c", opacity: 0.3 }]);
  expect(() => layerOps({ id: "x", patch: {} }, undefined, FPS)).toThrow("isn’t in the project any more");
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

it("says that a layer at a place in a 3D scene isn't moved by hand, and changes the rest of it", () => {
  const held: RawLayer = { ...word, follow: { scene: "room" } };
  expect(() => layerOps({ id: "w", patch: { x: 120 } }, held, FPS)).toThrow("held at a point in a 3D scene");
  // It grows about its point, and its own place stays what it goes back to.
  expect(layerOps({ id: "w", patch: { grow: 0.5, x: 50, y: 100 } }, held, FPS)).toEqual([{ op: "update_text", id: "w", size_px: 62, tracking_px: 1 }]);
  expect(layerOps({ id: "w", patch: { letGo: true } }, held, FPS)).toEqual([{ op: "set_layer", layer: "w", follow: null }]);
  expect(layerOps({ id: "w", patch: { words: "Hi" } }, held, FPS)).toEqual([{ op: "update_text", id: "w", text: "Hi" }]);
  expect(layerOps({ id: "w", patch: { x: 120 } }, { ...word, follow: { clip: "talk" } }, FPS)).toEqual([{ op: "update_text", id: "w", x: 120 }]);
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

it("leaves out what stays as it is, so the engine doesn't refuse the whole group", () => {
  const same = { ...word, text: "We", color: "#FFFFFF", opacity: 0.5 };
  expect(layerOps({ id: "w", patch: { words: "We", color: "#ffffff", opacity: 50, x: 100, size: 124, scale: 100, turn: 0, shift: 0 } }, same, FPS)).toEqual([]);
  expect(layerOps({ id: "c", patch: { end: 210, scale: 50 } }, card, FPS)).toEqual([]);
});

it("moves one that begins between two frames to the very start, its end with it", () => {
  // It begins at 31.6 frames and is seen from the 32nd.
  expect(layerOps({ id: "w", patch: { shift: -32 } }, word, FPS)).toEqual([{ op: "set_layer", layer: "w", start: "0", duration: "8/25" }]);
});

it("keeps all of a small drawing's scale, and one that differs by direction", () => {
  const small: RawLayer = { id: "s", kind: "vector", x: 0, y: 0, scale: 0.0123456, keyframes: [{ property: "scale", keys: [{ at: "0", value: { x: 2, y: 0.5 } }] }] };
  expect(layerOps({ id: "s", patch: { grow: 1.1 } }, small, FPS)).toEqual([{ op: "update_vector", id: "s", scale: 0.01358016 }]);
  // From 2.46912 % across to twice that.
  expect(layerOps({ id: "s", patch: { scale: 4.93824 } }, small, FPS)).toEqual([{ op: "set_keyframes", layer: "s", property: "scale", keys: [{ at: "0", value: { x: 4, y: 1 }, ease: "linear" }] }]);
});

it("turns by one key, and takes it away at 0", () => {
  expect(layerOps({ id: "w", patch: { turn: 12.3456 } }, word, FPS)).toEqual([{ op: "set_keyframes", layer: "w", property: "rotation", keys: [{ at: "0", value: 12.346, ease: "linear" }] }]);
  expect(layerOps({ id: "w", patch: { turn: 0 } }, { ...word, keyframes: [{ property: "rotation", keys: [{ at: "0", value: 30 }] }] }, FPS)).toEqual([{ op: "clear_keyframes", layer: "w", property: "rotation" }]);
});

describe("trimming what is animated", () => {
  /** On for 3 s: fades and slides in for a fifth of a second, fades out for the last half. */
  const moving: RawLayer = {
    id: "m",
    kind: "text",
    text: "Hi",
    motion: { start: "1", duration: "3", opacity: { base: 0, tracks: [{ amount: 1, start: "0", duration: "1/5" }, { amount: -1, start: "5/2", duration: "1/2" }] } },
    keyframes: [{ property: "position", keys: [{ at: "0", value: { x: 0, y: 0 } }, { at: "1/5", value: { x: 9, y: 0 } }, { at: "14/5", value: { x: 9, y: 0 } }, { at: "3", value: { x: 50, y: 0 } }] }],
  };
  const trim = (edge: "start" | "end", by: number) => {
    const seq = { layers: layersOf([moving], FPS, 900), fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" } };
    return changesIn(seq, ["m"], { do: "trim", edge, by }).flatMap((c) => layerOps(c, moving, FPS));
  };
  type Moved = { op: string; motion?: { opacity: { tracks: { start: string; duration: string }[] }; start?: string }; keys?: { at: string }[]; start?: string; duration?: string };
  const summary = (ops: unknown[]) => {
    const [time, motion, path] = ["set_layer", "set_motion", "set_keyframes"].map((op) => (ops as Moved[]).find((o) => o.op === op));
    return { time: [time?.start, time?.duration], fades: motion?.motion!.opacity.tracks.map((t) => [t.start, t.duration]), own: motion?.motion!.start, path: path?.keys!.map((k) => k.at) };
  };

  it("takes the way out along with the end", () => {
    expect(summary(trim("end", -30))).toEqual({ time: [undefined, "2"], fades: [["0", "1/5"], ["3/2", "1/2"]], own: undefined, path: ["0", "1/5", "9/5", "2"] });
    expect(summary(trim("end", 15)).fades).toEqual([["0", "1/5"], ["3", "1/2"]]);
  });

  it("takes the way in along with the start, the way out staying where it is in the film", () => {
    // Half a second later: on its own clock the way out is half a second earlier.
    expect(summary(trim("start", 15))).toEqual({ time: ["3/2", "5/2"], fades: [["0", "1/5"], ["2", "1/2"]], own: undefined, path: ["0", "1/5", "23/10", "5/2"] });
  });

  it("shortens both evenly when they no longer fit", () => {
    // 11 frames for the 21 they take.
    const { time, fades, path } = summary(trim("end", -79));
    expect(time[1]).toBe("11/30");
    const [quick, slow] = fades!.map(([, d]) => Number(d!.split("/")[0]) / Number(d!.split("/")[1]));
    expect([quick, slow! / quick!]).toEqual([expect.closeTo((0.2 * 11) / 21, 4), expect.closeTo(2.5, 3)]);
    expect(path).toHaveLength(4);
  });

  it.each(["30000/1001", "24000/1001", "60000/1001", "25"])("squeezes at %s frames a second to times the engine takes", (rate) => {
    const fps = parseTime(rate);
    const busy: RawLayer = { id: "b", kind: "vector", start: "1001/30000", duration: "3", keyframes: [{ property: "position", keys: ["0", "1/3", "7/9", "2", "3"].map((at, i) => ({ at, value: { x: i, y: 0 } })) }] };
    const seq = { layers: layersOf([busy], fps, 900), fps: 30, frame: { width: 1920, height: 1080, backdrop: "#000000" } };
    for (const by of [-1, -17, -40]) {
      const ops = changesIn(seq, ["b"], { do: "trim", edge: "end", by }).flatMap((c) => layerOps(c, busy, fps)) as Moved[];
      const [time, path] = [ops.find((o) => o.op === "set_layer")!, ops.find((o) => o.op === "set_keyframes")!];
      const times = [time.duration!, ...path.keys!.map((k) => k.at)].map(parseTime);
      expect(times.every((t) => t.d <= 1000000n)).toBe(true);
      const [length, ...at] = times.map((t) => Number(t.n) / Number(t.d));
      expect(at.at(-1)!).toBeLessThanOrEqual(length! + 1e-9);
      expect(length! - at.at(-1)!).toBeLessThan(0.5 / 24);
      expect([...at].sort((a, b) => a - b)).toEqual(at);
    }
  });
});

it("changes a number that counts: its keys, how it is written, or the words around it, and nothing else", () => {
  const keys = [{ at: "0", value: 0 }, { at: "2", value: 100, ease: "ease_out" as const }];
  const n: RawLayer = { id: "n", kind: "text", text: "{number} %", number: { decimals: 0 }, start: "1", duration: "4", keyframes: [{ property: "number", keys }] };
  const lane = (keys: object[]) => ({ op: "set_keyframes", layer: "n", property: "number", keys });
  const ops = (count: object, raw = n) => layerOps({ id: "n", patch: { count } }, raw, FPS);
  expect(layersOf([n], FPS, 300)[0]).toMatchObject({ words: "100 %", count: { before: "", after: " %", from: 0, to: 100, takes: 60, decimals: 0, separator: "none" } });
  expect(ops({ to: 250 })).toEqual([lane([keys[0]!, { ...keys[1]!, value: 250 }])]);
  expect(ops({ from: 5 })).toEqual([lane([{ ...keys[0]!, value: 5 }, keys[1]!])]);
  expect(ops({ takes: 45 })).toEqual([lane([keys[0]!, { ...keys[1]!, at: "3/2" }])]);
  expect(ops({ decimals: 2 })).toEqual([{ op: "update_text", id: "n", number: { decimals: 2 } }]);
  expect(ops({ separator: "comma" })).toEqual([{ op: "update_text", id: "n", number: { decimals: 0, separator: "," } }]);
  // Taken away by leaving it out, with the rest of the number as it was.
  const parted: RawLayer = { ...n, number: { decimals: 1, value: 3, separator: "." } };
  expect(layersOf([parted], FPS, 300)[0]).toMatchObject({ count: { separator: "point" } });
  expect(ops({ separator: "none" }, parted)).toEqual([{ op: "update_text", id: "n", number: { decimals: 1, value: 3 } }]);
  expect(ops({ decimals: 0 }, parted)).toEqual([{ op: "update_text", id: "n", number: { decimals: 0, value: 3, separator: "." } }]);
  // As it is already: the engine would refuse that.
  expect(ops({ from: 0, to: 100, takes: 60, decimals: 0, separator: "none" })).toEqual([]);
  // Keys in between keep their value, and their place in the time it takes.
  const held = { ...n, keyframes: [{ property: "number", keys: [keys[0]!, { at: "1", value: 80 }, keys[1]!] }] };
  expect(ops({ takes: 30 }, held)).toEqual([lane([keys[0]!, { at: "1/2", value: 80 }, { ...keys[1]!, at: "1" }])]);
  expect(ops({ to: 90 }, held)).toEqual([lane([keys[0]!, { at: "1", value: 80 }, { ...keys[1]!, value: 90 }])]);
  // One that stands still begins to count.
  const still: RawLayer = { ...n, number: { decimals: 0, value: 7 }, keyframes: [] };
  expect(layersOf([still], FPS, 300)[0]).toMatchObject({ words: "7 %", count: { from: 7, to: 7, takes: 0 } });
  expect(ops({ to: 20, takes: 60 }, still)).toEqual([lane([{ at: "0", value: 7, ease: "linear" }, { at: "2", value: 20, ease: "ease_out" }])]);
});

it("sends when words arrive, and leaves the engine's own times of the ones that stay", () => {
  const l: RawLayer = { id: "l", kind: "text", text: "one two three", word_times: ["0", "1/7", "1"], start: "1", duration: "4" };
  const was = layersOf([l], FPS, 300)[0]!.arrives!;
  expect(was.map((t) => Math.round(t * 100) / 100)).toEqual([0, 4.29, 30]);
  expect(layerOps({ id: "l", patch: { arrives: [was[0]!, was[1]!, 45] } }, l, FPS)).toEqual([{ op: "update_text", id: "l", word_times: ["0", "1/7", "3/2"] }]);
  expect(layerOps({ id: "l", patch: { arrives: [] } }, l, FPS)).toEqual([{ op: "update_text", id: "l", word_times: [] }]);
  expect(layerOps({ id: "l", patch: { arrives: was } }, l, FPS)).toEqual([]);
});
