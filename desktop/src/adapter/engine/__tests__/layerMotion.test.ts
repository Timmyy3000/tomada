import { expect, it } from "vitest";
import { animationOf, type RawMotion } from "../layerMotion";

const FPS = { n: 30n, d: 1n };
const say = (m: RawMotion, lanes = undefined as Parameters<typeof animationOf>[1]) => animationOf(m, lanes, { n: 2n, d: 1n }, { x: 300, y: 900 }, FPS).map((a) => `${a.what} @${a.at}`);
const track = (amount: number, more = {}) => ({ amount, start: "0", duration: "1/2", stagger: "0", ...more });

it("says in words what a layer's motion does, and when", () => {
  expect(say({ opacity: { base: 0, tracks: [track(1), track(-1, { start: "3" })] } })).toEqual(["Fades in @60", "Fades out @150"]);
  expect(say({ opacity: { base: 0, tracks: [track(1, { duration: "0", stagger: "1/25" })] } })).toEqual(["Appears letter by letter @60"]);
  expect(say({ trim: { base: 0, tracks: [track(1)] }, blur: { base: 20, tracks: [track(-20)] } })).toEqual(["Draws itself @60", "Comes into focus @60"]);
  // A blur that stays is a look, not an animation.
  expect(say({ blur: { base: 64 } })).toEqual([]);
});

it("tells a slide from a change of size by where the depth leads", () => {
  const depth = (base: number, amount: number) => ({ base, tracks: [track(amount)] });
  const far = { focal: 1000, vanish_x: 300, vanish_y: -999100 };
  expect(say({ depth: depth(-0.012, 0.012), projection: far })).toEqual(["Moves up into place @60"]);
  expect(say({ depth: depth(0, 0.05), projection: far })).toEqual(["Moves up away @60"]);
  expect(say({ depth: depth(36, -36), projection: { focal: 100000, vanish_x: 100300, vanish_y: 900 } })).toEqual(["Moves left into place @60"]);
  expect(say({ depth: depth(400, -400), projection: { focal: 1000, vanish_x: 300, vanish_y: 900 } })).toEqual(["Grows into place @60"]);
});

it("names keyframes by their property", () => {
  expect(say({}, [{ property: "position", keys: [{ at: "1" }, { at: "2" }] }])).toEqual(["Position, 2 keyframes @90"]);
});
