import { describe, expect, it } from "vitest";
import { shiftAnchor } from "../references";

describe("shiftAnchor", () => {
  it("ignores edits after the anchor", () => expect(shiftAnchor("in @", "in @ now", 3)).toBe(3));
  it("shifts for insertions before it", () => expect(shiftAnchor("in @", "Cut in @", 3)).toBe(7));
  it("shifts for deletions before it", () => expect(shiftAnchor("Cut in @", "in @", 7)).toBe(3));
  it("returns null when the anchor itself is deleted", () => expect(shiftAnchor("in @", "in ", 3)).toBeNull());
  it("returns null when the anchor is replaced", () => expect(shiftAnchor("in @x", "in #x", 3)).toBeNull());
  it("is stable for no change", () => expect(shiftAnchor("a@", "a@", 1)).toBe(1));
});
