import { describe, expect, it } from "vitest";
import { fitStackHeights, movePanel, moveStackDivider, stackMinHeight } from "../model";
import { splitRefusal, NO_ROOM } from "../room";
import { DEFAULT_LAYOUT, STACK, type Layout } from "../types";

const round = (h: number[]) => h.map((x) => Math.round(x));

describe("stack minimums", () => {
  it("uses the largest minimum of a tab group", () => {
    expect(stackMinHeight({ tabs: ["media"], active: "media" })).toBe(STACK.minHeight.media);
    expect(stackMinHeight({ tabs: ["properties", "agent"], active: "properties" })).toBe(240);
  });
});

describe("fitStackHeights", () => {
  it("splits the room after the dividers by share", () => {
    expect(round(fitStackHeights([0.6, 0.4], [160, 160], 808))).toEqual([480, 320]);
  });

  it("raises a short stack to its minimum, taking from the others' slack", () => {
    expect(round(fitStackHeights([0.9, 0.1], [240, 160], 808))).toEqual([640, 160]);
    // Middle stack at its minimum gives nothing; the other two give in proportion to their slack.
    expect(round(fitStackHeights([0.5, 0.05, 0.45], [240, 160, 160], 816))).toEqual([347, 160, 293]);
  });

  it("clamps as the window shrinks, and keeps every minimum when even they do not fit", () => {
    expect(round(fitStackHeights([0.5, 0.5], [240, 160], 448))).toEqual([240, 200]);
    expect(round(fitStackHeights([0.5, 0.5], [240, 160], 208))).toEqual([240, 160]);
  });
});

describe("moveStackDivider", () => {
  it("takes from the nearest stack first, then the next, each down to its minimum", () => {
    expect(moveStackDivider([400, 200, 200], [240, 160, 160], 0, 460)).toEqual([460, 160, 180]);
    expect(moveStackDivider([400, 200, 200], [240, 160, 160], 1, 200)).toEqual([240, 160, 400]);
  });

  it("stops when every stack on the far side is at its minimum", () => {
    expect(moveStackDivider([400, 400], [240, 160], 0, 900)).toEqual([640, 160]);
  });
});

describe("splitRefusal", () => {
  const twoRight = movePanel(DEFAULT_LAYOUT, "properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
  const below = { kind: "split", side: "right", stackIndex: 1, edge: "bottom" } as const;

  it("refuses only when the column cannot hold every minimum plus the dividers", () => {
    // Agent 240 + Properties 160 + Media 280 + two dividers = 696.
    expect(splitRefusal(twoRight, "media", below, () => 696)).toBeNull();
    expect(splitRefusal(twoRight, "media", below, () => 695)).toBe(NO_ROOM);
    expect(splitRefusal(twoRight, "media", { kind: "column", side: "right" }, () => 695)).toBe(NO_ROOM);
  });

  it("needs 528 px for Media split with Agent", () => {
    const agentAlone = {
      ...DEFAULT_LAYOUT,
      left: { ...DEFAULT_LAYOUT.left, stacks: [{ tabs: ["media", "properties"], active: "media" }] },
      right: { ...DEFAULT_LAYOUT.right, stacks: [{ tabs: ["agent"], active: "agent" }] },
    } satisfies Layout;
    const split = { kind: "split", side: "right", stackIndex: 0, edge: "bottom" } as const;
    // Agent 240 + divider 8 + Media 280.
    expect(splitRefusal(agentAlone, "media", split, () => 528)).toBeNull();
    expect(splitRefusal(agentAlone, "media", split, () => 527)).toBe(NO_ROOM);
  });

  it("never refuses joining a tab group, or a column it cannot measure", () => {
    expect(splitRefusal(twoRight, "media", { kind: "tab", side: "right", stackIndex: 1 }, () => 100)).toBeNull();
    expect(splitRefusal(twoRight, "media", below, () => 0)).toBeNull();
  });
});
