import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ClipLevels } from "../../../domain/mix";
import { GainLine } from "../GainLine";
import { gainY } from "../gainMath";

/*
 * 10D clip volume gestures on an 84 px lane (band 16..82), 100 px a second, a 6 s clip at −4 dB with one +6 dB change
 * from 2 s to 4 s with 0.5 s ramps. One edit per drag; Escape cancels; nothing on a locked track.
 */
const levels: ClipLevels = { gainDb: -4, fadeIn: 0, fadeOut: 0, gains: [{ id: "lift", offset: 2, duration: 2, gainDb: 6, ramp: 0.5 }] };

function setup(editable = true) {
  const onCommit = vi.fn();
  const { container } = render(<GainLine clipId="s1" levels={levels} duration={6} pps={100} width={600} top={16} bottom={82} editable={editable} onCommit={onCommit} />);
  const at = (gain: string, i = 0) => container.querySelectorAll(`[data-gain="${gain}"]`)[i]!;
  return { onCommit, at, container };
}

/** Press on `el`, move by (dx, dy) and let go. */
function drag(el: Element, dx: number, dy: number, cancel = false) {
  fireEvent.pointerDown(el, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
  fireEvent.pointerMove(el, { clientX: 100 + dx, clientY: 100 + dy, pointerId: 1 });
  if (cancel) fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.pointerUp(el, { clientX: 100 + dx, clientY: 100 + dy, pointerId: 1 });
}

describe("10D clip volume line", () => {
  it("measures the readout: 8 px above the dragged point, inside the clip's right edge, never above its top", () => {
    // jsdom lays nothing out; give the pill a size so the placement runs as in the app.
    const W = 120;
    // Not 18: the unmeasured fallback sits 26 px up, which an 18 px pill + 8 would match.
    const H = 24;
    const sizes = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(W);
    const heights = vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(H);
    try {
      const { at } = setup();
      // The plateau to +6 dB total: the pill's bottom sits 8 px above it, centred on the plateau's middle (3 s).
      fireEvent.pointerDown(at("level"), { button: 0, clientX: 300, clientY: 100, pointerId: 1 });
      fireEvent.pointerMove(at("level"), { clientX: 300, clientY: 100 + gainY(6, 16, 82) - gainY(2, 16, 82), pointerId: 1 });
      const pill = screen.getByRole("status");
      expect(parseFloat(pill.style.top)).toBeCloseTo(gainY(6, 16, 82) - H - 8, 6);
      expect(parseFloat(pill.style.left)).toBe(300 - W / 2);
      fireEvent.keyDown(window, { key: "Escape" });
      fireEvent.pointerUp(at("level"), { clientX: 300, clientY: 100, pointerId: 1 });

      // The whole-clip line pressed near the clip's end and dragged to the top: clamped to the right edge and to 0.
      fireEvent.pointerDown(at("clip", 1), { button: 0, clientX: 590, clientY: 100, pointerId: 1 });
      fireEvent.pointerMove(at("clip", 1), { clientX: 590, clientY: -400, pointerId: 1 });
      const top = screen.getByRole("status");
      expect(parseFloat(top.style.left)).toBe(600 - W);
      expect(parseFloat(top.style.top)).toBe(0);
    } finally {
      sizes.mockRestore();
      heights.mockRestore();
    }
  });

  it("shows at rest only on a clip with level changes; a whole-clip gain alone waits for select or hover", () => {
    const { container } = setup();
    expect(container.querySelector("svg")).toHaveAttribute("data-automated");
    const bed = render(<GainLine clipId="m" levels={{ gainDb: -12, fadeIn: 0, fadeOut: 0, gains: [] }} duration={6} pps={100} width={600} top={16} bottom={82} editable onCommit={() => {}} />);
    expect(bed.container.querySelector("svg")).not.toHaveAttribute("data-automated");
  });

  it("puts the whole-clip readout above the pressed spot, whole values without a decimal", () => {
    const { at } = setup();
    fireEvent.pointerDown(at("clip"), { button: 0, clientX: 450, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(at("clip"), { clientX: 450, clientY: 100 + gainY(6, 16, 82) - gainY(-4, 16, 82), pointerId: 1 });
    const pill = screen.getByRole("status");
    expect(pill).toHaveTextContent(/^\+6 dB$/);
    expect(pill.style.left).toBe("450px");
  });

  it("leaves Alt, Shift, Ctrl and Cmd clicks to the clip: no gain drag, and the clip gets the press", () => {
    const onCommit = vi.fn();
    const clip = vi.fn();
    const { container } = render(
      <div onPointerDown={clip}>
        <GainLine clipId="s1" levels={levels} duration={6} pps={100} width={600} top={16} bottom={82} editable onCommit={onCommit} />
      </div>,
    );
    const hit = container.querySelector('[data-gain="clip"]')!;
    for (const mod of ["altKey", "shiftKey", "ctrlKey", "metaKey"]) {
      fireEvent.pointerDown(hit, { button: 0, clientX: 100, clientY: 100, pointerId: 1, [mod]: true });
      fireEvent.pointerMove(hit, { clientX: 100, clientY: 60, pointerId: 1 });
      fireEvent.pointerUp(hit, { clientX: 100, clientY: 60, pointerId: 1 });
    }
    expect(clip).toHaveBeenCalledTimes(4);
    expect(onCommit).not.toHaveBeenCalled();
  });

  it("draws the change's plateau at clip + change: −4 dB lifted by +6 sits at +2 dB", () => {
    const { at } = setup();
    expect(Number(at("level").getAttribute("y1"))).toBeCloseTo(gainY(2, 16, 82), 6);
    expect(Number(at("clip").getAttribute("y1"))).toBeCloseTo(gainY(-4, 16, 82), 6);
  });

  it("a plateau drag changes only that interval's relative gain, shows change and total, and commits once", () => {
    const { at, onCommit } = setup();
    fireEvent.pointerDown(at("level"), { button: 0, clientX: 300, clientY: 100, pointerId: 1 });
    // Up to where +6 total sits: the change becomes +10.
    const dy = gainY(6, 16, 82) - gainY(2, 16, 82);
    fireEvent.pointerMove(at("level"), { clientX: 300, clientY: 100 + dy, pointerId: 1 });
    expect(screen.getByRole("status")).toHaveTextContent("+10 dB change · +6 dB total");
    // Just above the plateau's middle (3 s at 100 px/s), not over the clip's name.
    const pill = screen.getByRole("status");
    expect(pill.style.left).toBe("300px");
    expect(parseFloat(pill.style.top)).toBeLessThan(gainY(6, 16, 82));
    fireEvent.pointerUp(at("level"), { clientX: 300, clientY: 100 + dy, pointerId: 1 });
    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(onCommit.mock.calls[0]![0]).toEqual({ type: "levelChange", clipId: "s1", change: { id: "lift", offset: 2, duration: 2, gainDb: 10, ramp: 0.5 } });
  });

  it("the flat line drags the whole clip's gain, snapping to 0 dB", () => {
    const { at, onCommit } = setup();
    drag(at("clip"), 0, gainY(0.3, 16, 82) - gainY(-4, 16, 82));
    expect(onCommit.mock.calls[0]![0]).toEqual({ type: "clipGain", clipId: "s1", gainDb: 0 });
  });

  it("outer diamonds move one edge, the other stays; inner diamonds change both ramps together", () => {
    const { at, onCommit } = setup();
    drag(at("start"), -50, 0); // half a second earlier
    expect(onCommit.mock.calls[0]![0].change).toMatchObject({ offset: 1.5, duration: 2.5, ramp: 0.5 });
    drag(at("end"), 30, 0);
    expect(onCommit.mock.calls[1]![0].change).toMatchObject({ offset: 2, duration: 2.3 });
    // The right inner diamond moving left lengthens both ramps.
    drag(at("ramp", 1), -20, 0);
    expect(onCommit.mock.calls[2]![0].change).toMatchObject({ offset: 2, duration: 2, ramp: 0.7 });
  });

  it("Escape cancels a drag: nothing is committed", () => {
    const { at, onCommit } = setup();
    drag(at("level"), 0, -20, true);
    expect(onCommit).not.toHaveBeenCalled();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("a plain click on the line selects the clip; only a move past 4 px changes the volume", () => {
    const onCommit = vi.fn();
    const onSelect = vi.fn();
    const { container } = render(<GainLine clipId="s1" levels={levels} duration={6} pps={100} width={600} top={16} bottom={82} editable onCommit={onCommit} onSelect={onSelect} />);
    const at = (gain: string) => container.querySelector(`[data-gain="${gain}"]`)!;
    // Still, or a 3 px jitter: a click, on the flat line, the plateau or a diamond.
    drag(at("clip"), 0, 0);
    drag(at("level"), 2, -2);
    drag(at("start"), 3, 0);
    expect(onSelect).toHaveBeenCalledTimes(3);
    expect(onCommit).not.toHaveBeenCalled();
    // A real drag edits and leaves the selection alone.
    drag(at("level"), 0, -20);
    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledTimes(3);
  });

  it("on a locked track the line shows but nothing can be dragged", () => {
    const { container } = setup(false);
    expect(container.querySelector("path")).not.toBeNull();
    expect(container.querySelector('[data-gain="clip"]')).toBeNull();
    expect(container.querySelector('[data-gain="level"]')).toBeNull();
    // The diamonds still show, without the resize cursor (CSS keys it on data-editable).
    expect(container.querySelector('[data-gain="start"]')).not.toBeNull();
    expect(container.querySelector("svg")!.hasAttribute("data-editable")).toBe(false);
    expect(setup().container.querySelector("svg")!.hasAttribute("data-editable")).toBe(true);
  });
});
