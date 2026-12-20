import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { conformanceProject, FPS, PLAYHEAD, SELECTED } from "../../../conformance/fixture";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

/** Geometry from redline v2 (design 10D, 1096 × 363). Pixels are checked by scripts/timeline-conformance.mjs. */
function setup() {
  const store = createEditorStore(new FixtureClient(), { project: conformanceProject(), frame: PLAYHEAD, selectedClipIds: SELECTED });
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
}
const TOOLBAR = 37;
const PPS = (1096 - 112 - 8) / 32;
const row = (ref: string) => screen.getByText(ref).closest<HTMLElement>("[data-track-id]")!;
const clipEl = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const px = (v: string) => Number.parseFloat(v);

describe("timeline matches 10D", () => {
  it("places rows at the measured panel y and heights, 6 px apart", () => {
    setup();
    const rows = { V3: [63, 30], V2: [99, 44], V1: [149, 44] } as const;
    for (const [ref, [y, h]] of Object.entries(rows)) {
      expect(TOOLBAR + px(row(ref).style.top)).toBe(y);
      expect(px(row(ref).style.height)).toBe(h);
    }
    // No CC row yet, so the sound rows start where CC would.
    expect(TOOLBAR + px(row("A1").style.top)).toBe(199);
    expect(px(row("A1").style.height)).toBe(36);
  });

  it("projects clips across the bed (Fit ends 8 px from the edge) with a 2 px trailing gap", () => {
    setup();
    const v2 = clipEl("c-product");
    expect(px(v2.style.left)).toBeCloseTo(12 * PPS, 6);
    expect(px(v2.style.width)).toBeCloseTo(8 * PPS - 2, 6);
    expect(v2).toHaveAttribute("data-selected");
    // No persistent trim handles: the edge zones draw nothing.
    expect(v2.querySelectorAll("[data-edge]")).toHaveLength(2);
  });

  it("gives every unlocked clip invisible edge trim zones with the resize cursor (item 29)", async () => {
    setup();
    // An unselected clip has them too, so hovering any clip edge shows the cursor.
    expect(clipEl("c-street")).not.toHaveAttribute("data-selected");
    expect(clipEl("c-street").querySelectorAll("[data-edge]")).toHaveLength(2);
    // @ts-expect-error node:fs has no types in the browser tsconfig
    const { readFileSync } = (await import("node:fs")) as { readFileSync: (p: string, e: string) => string };
    const handle = /^\.handle\s*{([^}]*)}/m.exec(readFileSync("src/features/timeline/Timeline.module.css", "utf8"))![1]!;
    expect(handle).toMatch(/cursor:\s*ew-resize/);
    expect(handle).not.toMatch(/background/);
  });

  it("labels the title clip and draws its keyframe diamonds at their times", () => {
    setup();
    const title = clipEl("c-title");
    expect(title).toHaveTextContent("Title · First walkthrough");
    const diamonds = [...title.querySelectorAll<HTMLElement>(".keyframe")];
    expect(diamonds.map((d) => px(d.style.left))).toEqual([0.5 * FPS, 1.4 * FPS].map((f) => (f * PPS) / FPS));
    expect(title).toHaveAttribute("data-keyframed");
  });

  it("starts sound bars after the name, and under it at 30% when the clip is too short", () => {
    setup();
    const music = clipEl("c-music").querySelector("svg.wave")!;
    expect(music).not.toHaveAttribute("data-under");
    expect(Number(music.querySelector("line")!.getAttribute("x1"))).toBeGreaterThan(8 + 12);
    const whoosh = clipEl("c-whoosh").querySelector("svg.wave")!;
    expect(whoosh).toHaveAttribute("data-under");
    expect(Number(whoosh.querySelector("line")!.getAttribute("x1"))).toBe(2);
  });

  it("puts the playhead shaft at 16 s from y 47 to 2 px past the last row", () => {
    setup();
    const line = document.querySelector<HTMLElement>("[data-playhead-line]")!;
    expect(line.style.transform).toBe(`translateX(${112 + 16 * PPS - 1}px)`);
    const head = document.querySelector<HTMLElement>("[data-playhead-head]")!;
    expect(TOOLBAR + px(head.style.top)).toBe(47);
  });
});
