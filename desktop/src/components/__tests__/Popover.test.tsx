import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Popover } from "../Popover";

/** Fake geometry: a 1000×600 window, a 200×300 popover, the trigger at `anchor`. */
let anchor = { left: 0, top: 0, width: 28, height: 28 };
const POP = { width: 200, height: 300 };
const rect = (left: number, top: number, width: number, height: number) =>
  ({ left, top, width, height, x: left, y: top, right: left + width, bottom: top + height, toJSON: () => ({}) }) as DOMRect;
const isPopover = (el: Element) => el.getAttribute("role") === "dialog";

beforeEach(() => {
  vi.stubGlobal("innerWidth", 1000);
  vi.stubGlobal("innerHeight", 600);
  const bcr = Element.prototype.getBoundingClientRect;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (this.querySelector("[data-popover-trigger]")) return rect(anchor.left, anchor.top, anchor.width, anchor.height);
    return bcr.call(this);
  });
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (this: HTMLElement) {
    return isPopover(this) ? POP.width : 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    return isPopover(this) ? POP.height : 0;
  });
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const open = (align: "start" | "end" = "start") =>
  render(
    <Popover open onClose={() => {}} label="Menu" placement="below" align={align} trigger={<button data-popover-trigger>⋯</button>}>
      <p>Items</p>
    </Popover>,
  );
const at = (pop: HTMLElement) => [parseFloat(pop.style.left), parseFloat(pop.style.top)];

describe("Popover placement", () => {
  it("renders at the body, below the trigger when there is room", () => {
    anchor = { left: 400, top: 100, width: 28, height: 28 };
    const { container } = open();
    const pop = screen.getByRole("dialog", { name: "Menu" });
    expect(container.contains(pop)).toBe(false);
    expect(pop.parentElement).toBe(document.body);
    expect(pop).not.toHaveAttribute("data-flipped");
    expect(at(pop)).toEqual([400, 133]);
  });

  it("flips above a trigger near the bottom of the window", () => {
    anchor = { left: 400, top: 520, width: 28, height: 28 };
    open();
    const pop = screen.getByRole("dialog", { name: "Menu" });
    expect(pop).toHaveAttribute("data-flipped");
    expect(at(pop)).toEqual([400, 520 - 5 - 300]);
  });

  it("shifts to stay inside the window on every edge", () => {
    // End-aligned near the left edge: x would be −152, so it moves to the 8 px margin.
    anchor = { left: 20, top: 100, width: 28, height: 28 };
    open("end");
    expect(at(screen.getByRole("dialog", { name: "Menu" }))).toEqual([8, 133]);
  });

  it("moves up and left when neither side has room", () => {
    // More room below (292) than above (280): stays below, y 312…612 and x 960…1160 are pulled in.
    anchor = { left: 960, top: 280, width: 28, height: 28 };
    open();
    const pop = screen.getByRole("dialog", { name: "Menu" });
    expect(pop).not.toHaveAttribute("data-flipped");
    expect(at(pop)).toEqual([1000 - 8 - 200, 600 - 8 - 300]);
  });
});

describe("Popover closing", () => {
  function Harness() {
    const [isOpen, setOpen] = useState(true);
    return (
      <>
        <Popover
          open={isOpen}
          onClose={() => setOpen(false)}
          label="Menu"
          trigger={
            <button data-popover-trigger onClick={() => setOpen((o) => !o)}>
              Open
            </button>
          }
        >
          <button>Inside</button>
        </Popover>
        <button>Outside</button>
      </>
    );
  }

  it("stays open for clicks inside it, closes on an outside click", () => {
    render(<Harness />);
    fireEvent.pointerDown(screen.getByRole("button", { name: "Inside" }));
    expect(screen.getByRole("dialog", { name: "Menu" })).toBeInTheDocument();
    fireEvent.pointerDown(screen.getByRole("button", { name: "Outside" }));
    expect(screen.queryByRole("dialog", { name: "Menu" })).not.toBeInTheDocument();
  });

  it("closes on Escape and returns focus to the trigger", async () => {
    const user = userEvent.setup({ delay: null });
    render(<Harness />);
    screen.getByRole("button", { name: "Inside" }).focus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Menu" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open" })).toHaveFocus();
  });
});

it("opened by being pointed at, it takes neither Escape nor the focus from where the person types", () => {
  const onClose = vi.fn();
  const cancelled = vi.fn();
  render(
    <>
      <input aria-label="Width" onKeyDown={(e) => e.key === "Escape" && cancelled()} />
      <Popover open passive onClose={onClose} label="Last steps" trigger={<button data-popover-trigger>Line</button>}>
        <p>Steps</p>
      </Popover>
    </>,
  );
  const field = screen.getByLabelText("Width");
  field.focus();
  fireEvent.keyDown(field, { key: "Escape" });
  expect(cancelled).toHaveBeenCalledTimes(1);
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(field).toHaveFocus();
});
