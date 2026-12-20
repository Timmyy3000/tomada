import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { Splitter, type SplitterProps } from "../Splitter";

/** A splitter sizing one panel, with the live preview applied like the shell does. */
function Harness(props: Partial<SplitterProps> & { initial?: number; onCommitSpy?: (px: number) => void }) {
  const [stored, setStored] = useState(props.initial ?? 240);
  const [live, setLive] = useState<number | null>(null);
  return (
    <>
      <Splitter
        orientation="vertical"
        label="Resize Media panel"
        value={live ?? stored}
        min={200}
        max={480}
        direction={1}
        onPreview={setLive}
        onCommit={(px) => {
          props.onCommitSpy?.(px);
          setStored(px);
        }}
        {...props}
      />
      <output data-testid="stored">{stored}</output>
    </>
  );
}

const sep = () => screen.getByRole("separator", { name: "Resize Media panel" });
const stored = () => Number(screen.getByTestId("stored").textContent);

describe("Splitter", () => {
  it("exposes separator semantics and focus", () => {
    render(<Harness />);
    expect(sep()).toHaveAttribute("aria-orientation", "vertical");
    expect(sep()).toHaveAttribute("aria-valuenow", "240");
    expect(sep()).toHaveAttribute("aria-valuemin", "200");
    expect(sep()).toHaveAttribute("aria-valuemax", "480");
    expect(sep()).toHaveAttribute("tabindex", "0");
  });

  it("steps 16 px with arrows, 64 with Shift, and clamps", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    sep().focus();
    await user.keyboard("{ArrowRight}");
    expect(stored()).toBe(256);
    await user.keyboard("{Shift>}{ArrowRight}{/Shift}");
    expect(stored()).toBe(320);
    await user.keyboard("{ArrowLeft}{ArrowLeft}");
    expect(stored()).toBe(288);
    await user.keyboard("{Shift>}{ArrowLeft}{ArrowLeft}{/Shift}");
    expect(stored()).toBe(200);
    expect(sep()).toHaveAttribute("aria-valuenow", "200");
    await user.keyboard("{End}");
    expect(stored()).toBe(480);
    await user.keyboard("{Shift>}{ArrowRight}{/Shift}");
    expect(stored()).toBe(480);
    await user.keyboard("{Home}");
    expect(stored()).toBe(200);
  });

  it("reverses direction for panels on the far side, and uses up/down when horizontal", async () => {
    const user = userEvent.setup();
    render(<Harness orientation="horizontal" direction={-1} min={120} max={640} initial={300} />);
    sep().focus();
    await user.keyboard("{ArrowUp}");
    expect(stored()).toBe(316);
    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(stored()).toBe(284);
    await user.keyboard("{ArrowLeft}");
    expect(stored()).toBe(284);
  });

  it("drags live, commits once on release, and clamps to the limits", () => {
    const commit = vi.fn();
    render(<Harness onCommitSpy={commit} />);
    fireEvent.pointerDown(sep(), { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(sep(), { pointerId: 1, clientX: 340 });
    expect(sep()).toHaveAttribute("aria-valuenow", "280");
    expect(stored()).toBe(240);
    fireEvent.pointerMove(sep(), { pointerId: 1, clientX: 900 });
    expect(sep()).toHaveAttribute("aria-valuenow", "480");
    fireEvent.pointerUp(sep(), { pointerId: 1, clientX: 900 });
    expect(commit).toHaveBeenCalledTimes(1);
    expect(stored()).toBe(480);
  });

  it("Escape during a drag restores the size from before it", () => {
    const commit = vi.fn();
    const outer = vi.fn();
    window.addEventListener("keydown", outer);
    render(<Harness onCommitSpy={commit} />);
    fireEvent.pointerDown(sep(), { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(sep(), { pointerId: 1, clientX: 400 });
    expect(sep()).toHaveAttribute("aria-valuenow", "340");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(sep()).toHaveAttribute("aria-valuenow", "240");
    fireEvent.pointerMove(sep(), { pointerId: 1, clientX: 450 });
    fireEvent.pointerUp(sep(), { pointerId: 1, clientX: 450 });
    expect(sep()).toHaveAttribute("aria-valuenow", "240");
    expect(commit).not.toHaveBeenCalled();
    // The shell's own Escape (leave expanded viewer) must not also fire.
    expect(outer).not.toHaveBeenCalled();
    window.removeEventListener("keydown", outer);
  });

  it("a click without movement commits nothing; double-click and Enter toggle", async () => {
    const user = userEvent.setup();
    const commit = vi.fn();
    const toggle = vi.fn();
    render(<Harness onCommitSpy={commit} onToggle={toggle} />);
    await user.dblClick(sep());
    expect(commit).not.toHaveBeenCalled();
    expect(toggle).toHaveBeenCalledTimes(1);
    sep().focus();
    await user.keyboard("{Enter}");
    expect(toggle).toHaveBeenCalledTimes(2);
  });
});
