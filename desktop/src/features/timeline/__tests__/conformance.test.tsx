import { fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { conformanceProject, FPS, PLAYHEAD, SELECTED } from "../../../conformance/fixture";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";
import { TRACK_AREA_LEFT } from "../timelineMath";
import { envelopePath, soundLayout } from "../Waveform";
// jsdom can't decode sound: draw these clips from fixed peaks (real decoding is covered in media/__tests__/peaks).
vi.mock("../../media/peaks", async (orig) => {
  const { fakePeaks } = await import("../../../test/fakePeaks");
  return { ...(await orig<object>()), usePeaks: () => fakePeaks };
});

/** The timeline's geometry as designed, in a panel 1096 px wide. */
function setup() {
  const store = createEditorStore(new FixtureClient(), { project: conformanceProject(), frame: PLAYHEAD, selectedClipIds: SELECTED });
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
}
const TOOLBAR = 42;
// Fit: 32 s between the track heads and 10 px at the right.
const PPS = (1096 - TRACK_AREA_LEFT - 10) / 32;
const row = (ref: string) => document.querySelector<HTMLElement>(`[data-track-id="t-${ref.toLowerCase()}"]`)!;
const clipEl = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const px = (v: string) => Number.parseFloat(v);

describe("timeline matches its design", () => {
  it("places rows at the measured panel y and heights, 4 px apart", () => {
    setup();
    const rows = { V3: [70, 30], V2: [104, 52], V1: [160, 52] } as const;
    for (const [ref, [y, h]] of Object.entries(rows)) {
      expect(TOOLBAR + px(row(ref).style.top)).toBe(y);
      expect(px(row(ref).style.height)).toBe(h);
    }
    // No CC row yet, so the sound rows start where CC would.
    expect(TOOLBAR + px(row("A1").style.top)).toBe(216);
    expect(px(row("A1").style.height)).toBe(42);
  });

  it("projects clips across the bed (Fit ends 10 px from the edge) with a 2 px trailing gap", () => {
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
    const { readFileSync } = (await import("node:fs")) as { readFileSync: (p: string, e: string) => string };
    const handle = /^\.handle\s*{([^}]*)}/m.exec(readFileSync("src/features/timeline/Timeline.module.css", "utf8"))![1]!;
    expect(handle).toMatch(/cursor:\s*ew-resize/);
    expect(handle).not.toMatch(/background/);
  });

  it("labels the title clip and draws its keyframe diamonds at their times", () => {
    setup();
    const title = clipEl("c-title");
    expect(title).toHaveTextContent("First walkthrough");
    const diamonds = [...title.querySelectorAll<HTMLElement>(".keyframe")];
    [0.5, 1.4].forEach((sec, i) => expect(px(diamonds[i]!.style.left)).toBeCloseTo(sec * PPS, 3));
    expect(diamonds).toHaveLength(2);
    expect(title).toHaveAttribute("data-keyframed");
  });

  it("sound: the name on its own row, bars across the whole clip below it; too short for 3 characters, only the bars", () => {
    setup();
    const music = clipEl("c-music");
    const wave = music.querySelector("svg.wave")!;
    const bars = [...wave.querySelector("path")!.getAttribute("d")!.matchAll(/M(-?[\d.]+) (-?[\d.]+)V(-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2]), Number(m[3])] as const);
    // One every 3 px, from the clip's left edge to its right, not after the name.
    expect(bars[0]![0]).toBe(1.5);
    expect(bars[1]![0]).toBe(4.5);
    expect(parseFloat(wave.getAttribute("width")!) - bars.at(-1)![0]).toBeLessThan(3);
    // Below the name's row and 3 px above the clip's foot, about the same middle.
    const middle = (15 + 42 - 3) / 2;
    for (const [, top, foot] of bars) {
      expect(top).toBeGreaterThanOrEqual(15);
      expect(foot).toBeLessThanOrEqual(42 - 3);
      expect((top + foot) / 2).toBeCloseTo(middle, 1);
    }
    expect(music.querySelector(".name")).not.toHaveAttribute("data-hidden");
    // whoosh.wav is 1.4 s, about 40 px: too short for its name, with bars from edge to edge.
    const whoosh = clipEl("c-whoosh");
    expect(whoosh.getAttribute("aria-label")).toMatch(/^whoosh\.wav, A3/);
    expect(whoosh.querySelector("svg.wave path")!.getAttribute("d")).toMatch(/^M1\.5 /);
  });

  it("never lets a name push the waveform: it always spans the clip, the name ellipsises above it or hides", () => {
    // "tal…" is about 27 px.
    expect(soundLayout(400, 44, 27)).toEqual({ nameHidden: false, waveTop: 15 });
    expect(soundLayout(74, 36, 27)).toEqual({ nameHidden: false, waveTop: 15 });
    // 42 px less two 8 px insets is 26: "tal…" doesn't fit, so the name hides rather than show two characters.
    expect(soundLayout(42, 36, 27)).toEqual({ nameHidden: true, waveTop: 3 });
    // sfx-pop at 16 px: no room for a name; the waveform takes the full height.
    expect(soundLayout(16, 36, 22)).toEqual({ nameHidden: true, waveTop: 3 });
    // A lane under 36 px has no name row: full-height waveform, the name on hover and focus.
    expect(soundLayout(400, 28, 27)).toEqual({ nameHidden: true, waveTop: 3 });
  });

  it("draws a very short sound across the box it shows, not the few pixels of its time (sfx-pop at Fit)", () => {
    // 5 frames at Fit: 2.85 px of time, in a box its 8 px side padding keeps 16 px wide.
    const project = conformanceProject();
    project.sequence.clips = project.sequence.clips.map((c) => (c.id === "c-whoosh" ? { ...c, duration: 5 } : c));
    const real = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth")!;
    Object.defineProperty(HTMLElement.prototype, "offsetWidth", {
      configurable: true,
      get(this: HTMLElement) {
        return this.dataset.clipId === "c-whoosh" ? 16 : 0;
      },
    });
    try {
      const store = createEditorStore(new FixtureClient(), { project, frame: PLAYHEAD, selectedClipIds: SELECTED });
      render(
        <StoreContext.Provider value={store}>
          <Timeline />
        </StoreContext.Provider>,
      );
      expect(parseFloat(clipEl("c-whoosh").style.width)).toBeCloseTo(Math.max(2, (5 / FPS) * PPS - 2), 3);
      const wave = clipEl("c-whoosh").querySelector("svg[data-wave]")!;
      expect(wave.getAttribute("width")).toBe("16");
      // Bars from the box's left edge across it, not in its first 2.85 px.
      const xs = [...wave.querySelector("path")!.getAttribute("d")!.matchAll(/M(-?[\d.]+)/g)].map((m) => Number(m[1]));
      expect(Math.min(...xs)).toBeLessThan(3);
      expect(Math.max(...xs)).toBeGreaterThan(12);
    } finally {
      Object.defineProperty(HTMLElement.prototype, "offsetWidth", real);
    }
  });

  it("measures a hidden sound name at its real width, so it never flickers or stays hidden when it fits", () => {
    // As a browser does: display:none measures 0, visibility:hidden keeps the real width. Here "whoosh.wav" is 20 px.
    const real = Object.getOwnPropertyDescriptor(Element.prototype, "scrollWidth")!;
    Object.defineProperty(Element.prototype, "scrollWidth", {
      configurable: true,
      get(this: HTMLElement) {
        return this.classList.contains("name") && !this.hidden ? 20 : 0;
      },
    });
    try {
      setup();
      const name = clipEl("c-whoosh").querySelector(".name")!;
      // 3 characters and "…" at its real 2 px a character fit in the clip's 23 px, so the name shows.
      expect(name).not.toHaveAttribute("data-hidden");
      expect(name).not.toHaveAttribute("hidden");
    } finally {
      Object.defineProperty(Element.prototype, "scrollWidth", real);
    }
  });

  it("puts the playhead at 16 s, its shaft from y 46 to 8 px above the bottom of the panel", () => {
    setup();
    const line = document.querySelector<HTMLElement>("[data-playhead-line]")!;
    expect(line.style.transform).toBe(`translateX(${Math.round(TRACK_AREA_LEFT + 16 * PPS)}px)`);
    // Anchored to the bottom of the content, which is at least the scroller's height.
    expect(line.style.bottom).toBe("8px");
    expect(line.style.height).toBe("");
    const head = document.querySelector<HTMLElement>("[data-playhead-head]")!;
    expect(TOOLBAR + px(head.style.top)).toBe(46);
  });

  it("shows what V1's sound is linked to, centred between the two kind icons", () => {
    setup();
    fireEvent.focus(row("V1").querySelector("[data-grip]")!);
    const link = row("A1").querySelector<HTMLElement>("[class*=link]")!;
    // Centres: V1 at 160 + 26, A1 at 216 + 21 (panel y); the 13 px chain is centred between them.
    const a1Top = TOOLBAR + px(row("A1").style.top);
    expect(a1Top + px(link.style.top) + 6.5).toBe((160 + 26 + 216 + 21) / 2);
    // Only that pair: the music row below A1 holds no linked sound.
    expect(row("A2").querySelector("[class*=link]")).toBeNull();
  });

  it("builds the envelope mirrored about the centre, out along the top and back along the bottom", () => {
    expect(envelopePath([0, 3, 6], [0, 4, 0], 18)).toBe("M0 18 Q0 18 1.5 16 Q3 14 4.5 16 L6 18 Q6 18 4.5 20 Q3 22 1.5 20 L0 18 Z");
  });
});
