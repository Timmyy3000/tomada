import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { captionTrack } from "../../../domain/captions";
import type { CaptionStyle, Sequence } from "../../../domain/types";
import { CaptionOverlay, lineWidths } from "../CaptionOverlay";

const seq = (captions: Sequence["captions"]) => ({ fps: 30, frame: { width: 1920, height: 1080 }, tracks: [], clips: [], captions }) as unknown as Sequence;
const track = captionTrack([
  { id: "q1", start: 0, end: 30, text: "We started with a sketch." },
  { id: "q2", start: 30, end: 60, text: "This is our first pour.", style: { position: "top", background: "box" } },
]);

describe("Viewer caption (18C, 18F)", () => {
  it("shows the cue under the playhead in the track style, sized in project pixels", () => {
    render(<CaptionOverlay seq={seq(track)} frame={12} />);
    const box = screen.getByTestId("viewer-caption");
    expect(box).toHaveTextContent("We started with a sketch.");
    expect(box).toHaveAttribute("data-position", "bottom");
    const text = box.firstElementChild as HTMLElement;
    expect(text).toHaveAttribute("data-background", "none");
    expect(text.style.fontSize).toBe("calc(3.75cqw)");
    expect(text.style.fontWeight).toBe("600");
  });

  it("draws the outline outside the letters, in project pixels, and none without a width", () => {
    const outlined = { ...track, style: { ...track.style, color: "#ffd400", outlineColor: "#cc0000", outline: 9.6 }, cues: [track.cues[0]!, { ...track.cues[1]!, style: { outline: 0 } }] };
    const text = () => screen.getByTestId("viewer-caption").firstElementChild as HTMLElement;
    // As a browser breaks it: "We started " on the first line, 90 px tall, the rest on the second.
    let at = 0;
    vi.spyOn(window, "getComputedStyle").mockReturnValue({ lineHeight: "90px", font: "" } as CSSStyleDeclaration);
    vi.spyOn(document, "createRange").mockReturnValue({
      selectNodeContents: () => (at = 0),
      setStart: (_: Node, i: number) => (at = i),
      setEnd() {},
      getClientRects: () => [at < 11 ? { left: 20 + at * 10, right: 30 + at * 10, top: 5, bottom: 85 } : { left: (at - 11) * 10, right: (at - 10) * 10, top: 95, bottom: 175 }],
    } as unknown as Range);
    const { rerender } = render(<CaptionOverlay seq={seq(outlined)} frame={12} />);
    expect(text().style.color).toBe("rgb(255, 212, 0)");
    // Every line's outline is under every line's letters.
    const groups = [...text().querySelectorAll("g")];
    expect(groups.map((g) => g.getAttribute("fill"))).toEqual(["#cc0000", "#ffd400"]);
    for (const g of groups) expect([...g.children].map((l) => [l.textContent, l.getAttribute("x")])).toEqual([["We started", "20"], ["with a sketch.", "0"]]);
    expect(groups[0]).toHaveAttribute("stroke", "#cc0000");
    expect(text().style.getPropertyValue("--cap-outline")).toBe("calc(0.005 * 100cqw)");
    expect(text()).toHaveAttribute("data-outlined");
    rerender(<CaptionOverlay seq={seq(outlined)} frame={45} />);
    expect(text()).not.toHaveAttribute("data-outlined");
    expect(text().style.color).toBe("rgb(255, 212, 0)");
  });

  /** "One two" on one line, 10 px a character, in type of 100 px: the frame is as large as the page here. */
  const laid = () => {
    let at = 0;
    vi.spyOn(window, "getComputedStyle").mockReturnValue({ lineHeight: "125px", fontSize: "100px", font: "" } as CSSStyleDeclaration);
    vi.spyOn(document, "createRange").mockReturnValue({
      selectNodeContents: () => (at = 0),
      setStart: (_: Node, i: number) => (at = i),
      setEnd() {},
      getClientRects: () => [{ left: at * 10, right: at * 10 + 10, top: 0, bottom: 125 }],
    } as unknown as Range);
  };
  const spoken = (style: Partial<CaptionStyle>) => seq({ ...track, style: { ...track.style, size: 100, ...style }, cues: [{ id: "q", start: 30, end: 90, text: "One two", words: [0, 30] }] });
  const svg = () => screen.getByTestId("viewer-caption").querySelector("svg")!;
  const said = (of: Element) => [...of.querySelectorAll("text")].map((t) => [t.textContent, t.closest("g[fill]")!.getAttribute("fill"), t.getAttribute("x")]);

  it("shows the word that is spoken in its colour, and moves no other", () => {
    laid();
    const { rerender } = render(<CaptionOverlay seq={spoken({ look: "color" })} frame={30} />);
    expect(said(svg())).toEqual([["two", "#ffffff", "40"], ["One", "#ffd60a", "0"]]);
    rerender(<CaptionOverlay seq={spoken({ look: "color", highlight: "#00ff00" })} frame={60} />);
    expect(said(svg())).toEqual([["One", "#ffffff", "0"], ["two", "#00ff00", "40"]]);
    // Read out whole.
    expect(screen.getByTestId("viewer-caption").firstElementChild!.firstChild!.textContent).toBe("One two");
  });

  it("puts a box behind the spoken word, with letters that can be read on it and no outline", () => {
    laid();
    render(<CaptionOverlay seq={spoken({ look: "box", outline: 5 })} frame={60} />);
    const box = svg().querySelector("rect")!;
    const got = ["x", "width", "height", "rx"].map((k) => Number(box.getAttribute(k)!));
    [28, 54, 116, 16].forEach((v, i) => expect(got[i]).toBeCloseTo(v, 6));
    expect(box).toHaveAttribute("fill", "#ffd60a");
    expect(said(svg())).toEqual([["One", "#000000", "0"], ["One", "#ffffff", "0"], ["two", "#111111", "40"]]);
  });

  it("lets each word pop in as it is spoken, a little too large on its way", () => {
    laid();
    const { rerender } = render(<CaptionOverlay seq={spoken({ look: "pop" })} frame={59} />);
    expect(said(svg())).toEqual([["One", "#ffffff", "0"]]);
    const at = (frame: number) => {
      rerender(<CaptionOverlay seq={spoken({ look: "pop" })} frame={frame} />);
      const g = [...svg().querySelectorAll("g[transform]")].at(-1);
      return g ? [Number(g.getAttribute("opacity")), Number(/scale\(([\d.]+)\)/.exec(g.getAttribute("transform")!)![1])] : null;
    };
    // As src/spoken.rs: the frame it comes on counts, a thirtieth of a second old.
    expect(at(60)![0]).toBeCloseTo(1 / 30 / 0.08, 6);
    expect(at(60)![1]).toBeCloseTo(0.5 + 0.5 * (1 + 3.2 * (-5 / 6) ** 3 + 2.2 * (5 / 6) ** 2), 6);
    expect(at(62)![1]).toBeGreaterThan(1);
    expect(at(65)).toBeNull();
    expect(said(svg())).toEqual([["One", "#ffffff", "0"], ["two", "#ffffff", "40"]]);
  });

  it("counts words, not pieces: one broken at its hyphen is said once", () => {
    let at = 0;
    vi.spyOn(window, "getComputedStyle").mockReturnValue({ lineHeight: "125px", fontSize: "100px", font: "" } as CSSStyleDeclaration);
    // "a well-" and "known man".
    const box = () => (at < 7 ? { left: at * 10, right: at * 10 + 10, top: 0, bottom: 125 } : { left: (at - 7) * 10, right: (at - 7) * 10 + 10, top: 125, bottom: 250 });
    vi.spyOn(document, "createRange").mockReturnValue({ selectNodeContents: () => (at = 0), setStart: (_: Node, i: number) => (at = i), setEnd() {}, getClientRects: () => [box()] } as unknown as Range);
    const film = (look: "color" | "pop") => seq({ ...track, style: { ...track.style, look }, cues: [{ id: "q", start: 0, end: 90, text: "a well-known man", words: [0, 30, 60] }] });
    const { rerender } = render(<CaptionOverlay seq={film("color")} frame={40} />);
    const lit = () => said(svg()).filter(([, fill]) => fill === "#ffd60a").map(([text]) => text);
    expect(lit()).toEqual(["well-", "known"]);
    rerender(<CaptionOverlay seq={film("color")} frame={60} />);
    expect(lit()).toEqual(["man"]);
    rerender(<CaptionOverlay seq={film("pop")} frame={40} />);
    expect(said(svg()).map(([text]) => text)).toEqual(["a", "well-", "known"]);
  });

  it("keeps the comma of a word read to the left on its side", () => {
    laid();
    render(<CaptionOverlay seq={seq({ ...track, style: { ...track.style, look: "color" }, cues: [{ id: "q", start: 0, end: 90, text: "\u05e9\u05dc\u05d5\u05dd, hi", words: [0, 30] }] })} frame={40} />);
    expect(said(svg()).map(([text]) => text)).toEqual(["\u200f\u05e9\u05dc\u05d5\u05dd,\u200f", "hi"]);
  });

  it("goes to its own place, from a place that leaves room at the sides", () => {
    laid();
    // The frame is shown at half its size: its place is 90% of 960 across, the text 200 by 50 there.
    const rect = (width: number, height: number) => ({ width, height, left: 0, top: 0, right: width, bottom: height }) as DOMRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return this.dataset.position ? rect(864, 540) : rect(200, 50);
    });
    const at = (x: number, y: number, more: Partial<CaptionStyle> = {}) => {
      const { unmount } = render(<CaptionOverlay seq={spoken({ position: { x, y }, ...more })} frame={30} />);
      const { translate } = (screen.getByTestId("viewer-caption").firstElementChild as HTMLElement).style;
      unmount();
      return translate;
    };
    expect(at(960, 800)).toBe("0px 375px");
    expect(at(500, 300)).toBe("-230px 125px");
    // Away from the corner: 5%, half its size, and the box round it, which is 25 px in the frame.
    expect(at(5000, 5000, { background: "box" })).toBe(`${(1920 * 0.95 - 200 - 25) / 2 - 480}px ${(1080 * 0.95 - 50 - 25) / 2 - 25}px`);
  });

  it("uses a cue's own style over the track's, and nothing between cues or when hidden", () => {
    const { rerender } = render(<CaptionOverlay seq={seq(track)} frame={45} />);
    expect(screen.getByTestId("viewer-caption")).toHaveAttribute("data-position", "top");
    expect(screen.getByTestId("viewer-caption").firstElementChild).toHaveAttribute("data-background", "box");
    rerender(<CaptionOverlay seq={seq(track)} frame={60} />);
    expect(screen.queryByTestId("viewer-caption")).toBeNull();
    rerender(<CaptionOverlay seq={seq({ ...track, hidden: true })} frame={12} />);
    expect(screen.queryByTestId("viewer-caption")).toBeNull();
  });

  afterEach(() => vi.restoreAllMocks());

  it("narrows a wrapped caption to its widest line, as the engine sizes its box (review)", () => {
    // Layout as a browser gives it: two lines, 300 and 512.4 px wide, inside a 90% wrap width.
    const lines = (rects: { top: number; width: number }[]) =>
      vi.spyOn(document, "createRange").mockReturnValue({
        selectNodeContents() {},
        getClientRects: () => rects.map((r) => ({ left: 0, right: r.width, top: r.top, bottom: r.top + 80 })),
      } as unknown as Range);
    lines([
      { top: 10, width: 300 },
      { top: 100, width: 512.4 },
    ]);
    const { rerender } = render(<CaptionOverlay seq={seq(track)} frame={45} />);
    const text = screen.getByTestId("viewer-caption").firstElementChild as HTMLElement;
    expect(text.style.width).toBe("512.45px");
    // One line is already as wide as it is: no width set.
    lines([{ top: 10, width: 400 }]);
    rerender(<CaptionOverlay seq={seq(track)} frame={12} />);
    expect((screen.getByTestId("viewer-caption").firstElementChild as HTMLElement).style.width).toBe("");
  });

  it("measures a line of several rects from its left to its right (mixed directions or fonts, review)", () => {
    const rect = (left: number, right: number, top: number, bottom: number) => ({ left, right, top, bottom });
    // Line 1: Latin, a Hebrew word in a taller font, Latin. Line 2: one rect, overlapping line 1's box a little.
    expect(lineWidths([rect(100, 300, 10, 100), rect(300, 420, 4, 108), rect(420, 610, 10, 100), rect(150, 500, 96, 186)])).toEqual([510, 350]);
    // One line in pieces is one line, so the box isn't narrowed.
    expect(lineWidths([rect(0, 200, 10, 100), rect(200, 300, 4, 108)])).toEqual([300]);
    expect(lineWidths([])).toEqual([]);
  });

  describe("fonts that load late (review)", () => {
    const real = Object.getOwnPropertyDescriptor(document, "fonts");
    afterEach(() => (real ? Object.defineProperty(document, "fonts", real) : Reflect.deleteProperty(document, "fonts")));

    it("fits again once the cue's own face has loaded, and not after it's gone", async () => {
      let width = 500;
      vi.spyOn(document, "createRange").mockImplementation(
        () => ({ selectNodeContents() {}, getClientRects: () => [10, 100].map((top) => ({ left: 0, right: width, top, bottom: top + 80 })) }) as unknown as Range,
      );
      const loaded: (() => void)[] = [];
      const load = vi.fn((_font: string, _text: string) => new Promise<void>((r) => loaded.push(r)));
      Object.defineProperty(document, "fonts", { configurable: true, value: { load } });
      const bold = { ...track, style: { ...track.style, weight: 700 as const } };
      const { unmount } = render(<CaptionOverlay seq={seq(bold)} frame={12} />);
      const text = screen.getByTestId("viewer-caption").firstElementChild as HTMLElement;
      expect(load).toHaveBeenCalledWith('700 72px "DM Sans", "DM Sans"', "We started with a sketch.");
      expect(text.style.width).toBe("500.05px");
      // Bold is wider than the face it was first measured in.
      width = 540;
      // Every load asked for so far: StrictMode mounts twice, and only the second mount is still listening.
      await act(async () => loaded.forEach((done) => done()));
      expect(text.style.width).toBe("540.05px");
      // The next cue's face lands after the caption is gone: nothing is measured.
      unmount();
      const asked = loaded.length;
      render(<CaptionOverlay seq={seq(bold)} frame={12} />).unmount();
      expect(loaded.length).toBeGreaterThan(asked);
      const measured = vi.mocked(document.createRange).mock.calls.length;
      await act(async () => loaded.slice(asked).forEach((done) => done()));
      expect(document.createRange).toHaveBeenCalledTimes(measured);
    });
  });
});
