import { describe, expect, it } from "vitest";
import { DECK_SIZE, loadKey, planDeck, type Load } from "../deck";

const load = (assetId: string, start: number, sourceIn = 0, duration = 90, time = sourceIn / 30): Load => {
  const shown = { assetId, start, sourceIn, duration };
  return { key: loadKey(shown), assetUrl: `/demo/${assetId}.mp4`, shown, time };
};
const empty = () => Array.from({ length: DECK_SIZE }, () => null);

describe("planDeck", () => {
  it("puts the current clip in one slot and the next in the other", () => {
    const a = load("a", 0);
    const b = load("b", 90);
    const p = planDeck(empty(), a, b, null);
    expect(p.active).not.toBeNull();
    expect(p.standby).not.toBeNull();
    expect(p.active).not.toBe(p.standby);
    expect(p.slots[p.active!]).toBe(a);
    expect(p.slots[p.standby!]).toBe(b);
  });

  it("at the cut the standby becomes active without moving, and the old slot takes the clip after", () => {
    const [a, b, c] = [load("a", 0), load("b", 90), load("c", 180)];
    const first = planDeck(empty(), a, b, null);
    const cut = planDeck(first.slots, { ...b, time: b.time }, c, first.active);
    expect(cut.active).toBe(first.standby);
    // The outgoing slot is still on screen (held) until the incoming one presents: not reassigned yet.
    expect(cut.standby).toBeNull();
    expect(cut.slots[first.active!]).toBe(a);
    // Once the incoming slot is on screen, the freed slot preloads the next clip.
    const after = planDeck(cut.slots, b, c, cut.active);
    expect(after.standby).toBe(first.active);
    expect(after.slots[first.active!]).toBe(c);
  });

  it("keeps a split joint over contiguous source on the same slot", () => {
    const a = load("a", 0, 0, 90);
    const a2 = load("a", 90, 90, 90);
    const first = planDeck(empty(), a, null, null);
    const next = planDeck(first.slots, a2, null, first.active);
    expect(next.active).toBe(first.active);
  });

  it("is idempotent: planning twice from the same state gives the same slots", () => {
    const [a, b] = [load("a", 0), load("b", 90)];
    const p1 = planDeck(empty(), a, b, null);
    const p2 = planDeck(p1.slots, a, b, p1.active);
    expect(p2).toEqual(p1);
  });

  it("never reassigns the slot held on screen", () => {
    const [a, b, c] = [load("a", 0), load("b", 90), load("c", 500)];
    const first = planDeck(empty(), a, b, null);
    // A seek to an unrelated clip while `a` is on screen.
    const jump = planDeck(first.slots, c, null, first.active);
    expect(jump.active).not.toBe(first.active);
    expect(jump.slots[first.active!]).toBe(a);
  });
});
