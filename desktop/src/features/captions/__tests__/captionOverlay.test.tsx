import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { captionTrack } from "../../../domain/captions";
import type { Sequence } from "../../../domain/types";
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
