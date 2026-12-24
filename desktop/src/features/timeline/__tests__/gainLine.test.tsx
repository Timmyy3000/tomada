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
  it("says the volume by the pointer while it is dragged, whole values without a decimal", () => {
    const { at } = setup();
    fireEvent.pointerDown(at("clip"), { button: 0, clientX: 450, clientY: 100, pointerId: 1 });
    const y = 100 + gainY(6, 16, 82) - gainY(-4, 16, 82);
    fireEvent.pointerMove(at("clip"), { clientX: 450, clientY: y, pointerId: 1 });
    const says = screen.getByRole("status");
    expect(says).toHaveTextContent(/^\+6 dB$/);
    const [left, top] = says.style.transform.match(/[\d.]+/g)!.map(Number);
    expect(left).toBe(450 + 18);
    expect(top).toBeCloseTo(y + 18, 3);
    fireEvent.pointerUp(at("clip"), { clientX: 450, clientY: y, pointerId: 1 });
    expect(screen.queryByRole("status")).toBeNull();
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
    expect(screen.getByRole("status")).toHaveTextContent("+10 dB change+6 dB total");
    fireEvent.pointerUp(at("level"), { clientX: 300, clientY: 100 + dy, pointerId: 1 });
    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(onCommit.mock.calls[0]![0]).toEqual({ type: "levelChange", clipId: "s1", change: { id: "lift", offset: 2, duration: 2, gainDb: 10, ramp: 0.5 } });
  });

  it("the flat line drags the whole clip's gain, snapping to 0 dB", () => {
    const { at, onCommit } = setup();
    drag(at("clip"), 0, gainY(0.3, 16, 82) - gainY(-4, 16, 82));
    expect(onCommit.mock.calls[0]![0]).toEqual({ type: "clipGain", clipId: "s1", gainDb: 0 });
  });

  it("outer dots move one edge, the other stays; inner dots change both ramps together", () => {
    const { at, onCommit } = setup();
    drag(at("start"), -50, 0); // half a second earlier
    expect(onCommit.mock.calls[0]![0].change).toMatchObject({ offset: 1.5, duration: 2.5, ramp: 0.5 });
    drag(at("end"), 30, 0);
    expect(onCommit.mock.calls[1]![0].change).toMatchObject({ offset: 2, duration: 2.3 });
    // The right inner dot moving left lengthens both ramps.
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
    // Still, or a 3 px jitter: a click, on the flat line, the plateau or a dot.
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
    // The dots still show, without the resize cursor (CSS keys it on data-editable).
    expect(container.querySelector('[data-gain="start"]')).not.toBeNull();
    expect(container.querySelector("svg")!.hasAttribute("data-editable")).toBe(false);
    expect(setup().container.querySelector("svg")!.hasAttribute("data-editable")).toBe(true);
  });
});

it("shows the course keyframes give a clip's volume, says so on a press, and changes nothing", () => {
  const onCommit = vi.fn();
  const onSelect = vi.fn();
  const keyed: ClipLevels = { ...levels, keys: [{ at: 0, db: -20, ease: "linear" }, { at: 6, db: 0, ease: "linear" }] };
  const { container } = render(<GainLine clipId="s1" levels={keyed} duration={6} pps={100} width={600} top={16} bottom={82} editable onCommit={onCommit} onSelect={onSelect} />);
  expect([...container.querySelectorAll("[data-gain]")].map((e) => e.getAttribute("data-gain"))).toEqual(["keyed"]);
  const line = container.querySelector("[data-gain]")!;
  fireEvent.pointerDown(line, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
  expect(screen.getByRole("status")).toHaveTextContent("Keyframes set this volume");
  fireEvent.pointerMove(line, { clientX: 100, clientY: 60, pointerId: 1 });
  fireEvent.pointerUp(line, { clientX: 100, clientY: 60, pointerId: 1 });
  expect(screen.queryByRole("status")).toBeNull();
  expect(onCommit).not.toHaveBeenCalled();
  expect(onSelect).toHaveBeenCalledOnce();
});
