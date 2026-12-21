import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { conformanceProject, FPS, PLAYHEAD, SELECTED } from "../../../conformance/fixture";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";
import { envelopePath, soundLayout } from "../Waveform";
// jsdom can't decode sound: draw these clips from fixed peaks (real decoding is covered in media/__tests__/peaks).
vi.mock("../../media/peaks", async (orig) => {
  const { fakePeaks } = await import("../../../test/fakePeaks");
  return { ...(await orig<object>()), usePeaks: () => fakePeaks };
});

/** Geometry from design 10D (approved desktop changes, 1096 × 363). Pixels are checked by scripts/timeline-conformance.mjs. */
function setup() {
  const store = createEditorStore(new FixtureClient(), { project: conformanceProject(), frame: PLAYHEAD, selectedClipIds: SELECTED });
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
}
const TOOLBAR = 37;
// B = W − 164: a 144 px header and a 20 px right inset. 29.125 px/s at Fit across 32 s.
const PPS = (1096 - 164) / 32;
const row = (ref: string) => document.querySelector<HTMLElement>(`[data-track-id="t-${ref.toLowerCase()}"]`)!;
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

  it("projects clips across the bed (Fit ends 20 px from the edge) with a 2 px trailing gap", () => {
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
    expect(title).toHaveTextContent("Title · First walkthrough");
    const diamonds = [...title.querySelectorAll<HTMLElement>(".keyframe")];
    expect(diamonds.map((d) => px(d.style.left))).toEqual([0.5 * FPS, 1.4 * FPS].map((f) => (f * PPS) / FPS));
    expect(title).toHaveAttribute("data-keyframed");
  });

  it("draws sound as a smooth filled envelope after the name; a clip too short for 3 characters shows only the waveform", () => {
    setup();
    const music = clipEl("c-music");
    const path = music.querySelector("svg.wave path")!.getAttribute("d")!;
    // One closed, curved outline (no bars), starting 12 px after the name.
    expect(music.querySelectorAll("svg.wave line")).toHaveLength(0);
    expect(path).toMatch(/^M[\d.]+ 18 Q/);
    expect(path.endsWith(" Z")).toBe(true);
    expect(Number(/^M([\d.]+)/.exec(path)![1])).toBeGreaterThan(8 + 12);
    expect(music.querySelector(".name")).not.toHaveAttribute("data-hidden");
    // whoosh.wav is 1.4 s (about 39 px): no room for "who…", so the name hides, the waveform spans the clip
    // 4 px in from each end, and the name stays in the label and on hover.
    const whoosh = clipEl("c-whoosh");
    expect(whoosh.querySelector(".name")).toHaveAttribute("data-hidden");
    expect(whoosh).toHaveAttribute("title", "whoosh.wav");
    expect(whoosh.getAttribute("aria-label")).toMatch(/^whoosh\.wav, A3/);
    expect(whoosh.querySelector("svg.wave path")!.getAttribute("d")).toMatch(/^M4 18 /);
  });

  it("never lets a long name push the waveform out of a short clip: it goes behind the name (L10)", () => {
    // "talking-head.mp4" is about 110 px in 12 px semibold: 16 characters.
    // 10D on a wide clip: 12 px after the name.
    expect(soundLayout(400, 110, 16)).toEqual({ nameHidden: false, waveStart: 130 });
    // The founder's 141 px clip showed 12 px of waveform; now it spans the clip behind "talking-h…".
    expect(soundLayout(141, 110, 16)).toEqual({ nameHidden: false, waveStart: 4 });
    // 74 px showed none; the name still ellipsises (3 characters fit), the waveform spans behind it.
    expect(soundLayout(74, 110, 16)).toEqual({ nameHidden: false, waveStart: 4 });
    // sfx-pop at 16 px: no room for a name; the waveform takes all but 1 px at each end.
    expect(soundLayout(16, 50, 11)).toEqual({ nameHidden: true, waveStart: 1 });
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
      expect(parseFloat(clipEl("c-whoosh").style.width)).toBeCloseTo((5 / FPS) * PPS - 2, 1);
      const wave = clipEl("c-whoosh").querySelector("svg[data-wave]")!;
      expect(wave.getAttribute("width")).toBe("16");
      // From 1 px in across the box (a point every 3 px), not the first 2.85 px.
      const xs = [...wave.querySelector("path")!.getAttribute("d")!.matchAll(/[MQL](-?[\d.]+)/g)].map((m) => Number(m[1]));
      expect(Math.min(...xs)).toBe(1);
      expect(Math.max(...xs)).toBeGreaterThan(12);
    } finally {
      Object.defineProperty(HTMLElement.prototype, "offsetWidth", real);
    }
  });

  it("draws the waveform behind the name on a short clip, and the name stays above it", async () => {
    const { readFileSync } = (await import("node:fs")) as { readFileSync: (p: string, e: string) => string };
    const css = readFileSync("src/features/timeline/Timeline.module.css", "utf8");
    // The waveform is positioned; the name must be too, or the waveform paints over it.
    expect(/^\.clip\[data-audio\] \.name\s*{([^}]*)}/m.exec(css)![1]).toMatch(/position:\s*relative/);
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

  it("puts the playhead at 16 s (x 610), its shaft from y 47 to the bottom of the panel", () => {
    setup();
    const line = document.querySelector<HTMLElement>("[data-playhead-line]")!;
    expect(line.style.transform).toBe(`translateX(${144 + 16 * PPS - 1}px)`);
    expect(144 + 16 * PPS).toBe(610);
    // Anchored to the bottom of the content, which is at least the scroller's height.
    expect(line.style.bottom).toBe("0px");
    expect(line.style.height).toBe("");
    const head = document.querySelector<HTMLElement>("[data-playhead-head]")!;
    expect(TOOLBAR + px(head.style.top)).toBe(47);
  });

  it("links V1 to the attached sound row below with a 1.5 × 28 line centred between the role icons", () => {
    setup();
    const link = row("A1").querySelector<HTMLElement>("[class*=link]")!;
    // Centres: V1 at 149 + 22, A1 at 199 + 18 (panel y); the line is centred between them.
    const a1Top = TOOLBAR + px(row("A1").style.top);
    expect(a1Top + px(link.style.top) + 14).toBe((149 + 22 + 199 + 18) / 2);
    // Only that pair: the music row below A1 holds no linked sound.
    expect(row("A2").querySelector("[class*=link]")).toBeNull();
  });

  it("builds the envelope mirrored about the centre, out along the top and back along the bottom", () => {
    expect(envelopePath([0, 3, 6], [0, 4, 0], 18)).toBe("M0 18 Q0 18 1.5 16 Q3 14 4.5 16 L6 18 Q6 18 4.5 20 Q3 22 1.5 20 L0 18 Z");
  });
});
