import { useEffect, useState } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Button } from "../Button";
import { Chip } from "../Chip";
import { DialogFrame } from "../DialogFrame";
import { KeyDiamond } from "../KeyDiamond";
import { Menu, MenuItem } from "../Menu";
import { PointerReadout } from "../PointerReadout";
import { Popover } from "../Popover";
import { Section } from "../Section";
import { Slider } from "../Slider";
import { Switch } from "../Switch";
import { Tabs } from "../Tabs";
import { TextField } from "../TextField";

describe("Menu", () => {
  it("opens on the checked item, moves by keys, and keeps an item that can't be used reachable with its reason", async () => {
    const user = userEvent.setup();
    const cut = vi.fn();
    render(
      <Menu label="Clip">
        <MenuItem keys="Ctrl+K">Split</MenuItem>
        <MenuItem checked>Snap</MenuItem>
        <MenuItem reason="V1 is locked." onClick={cut}>
          Cut
        </MenuItem>
        <MenuItem disabled>Paste</MenuItem>
      </Menu>,
    );
    expect(screen.getByRole("menuitemcheckbox", { name: "Snap", checked: true })).toHaveFocus();
    expect(screen.getByRole("menuitem", { name: "Split" })).toHaveAttribute("aria-keyshortcuts", "Control+K");
    await user.keyboard("{ArrowDown}");
    const refused = screen.getByRole("menuitem", { name: "Cut" });
    expect(refused).toHaveFocus();
    expect(refused).toHaveAccessibleDescription("V1 is locked.");
    await user.keyboard("{Enter}");
    expect(cut).not.toHaveBeenCalled();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("menuitem", { name: "Split" })).toHaveFocus();
  });
});

it("Tabs move and choose with the arrow keys, as tabs or as a value", async () => {
  const user = userEvent.setup();
  const Both = ({ choice }: { choice: boolean }) => {
    const [v, set] = useState("a");
    return <Tabs label="Kind" choice={choice} value={v} onChange={set} options={["a", "b", "c"].map((x) => ({ value: x, label: x }))} />;
  };
  const { unmount } = render(<Both choice={false} />);
  await user.tab();
  await user.keyboard("{ArrowLeft}");
  expect(screen.getByRole("tab", { name: "c", selected: true })).toHaveFocus();
  unmount();
  render(<Both choice />);
  await user.tab();
  await user.keyboard("{End}{ArrowRight}{ArrowRight}");
  expect(screen.getByRole("radio", { name: "b", checked: true })).toHaveFocus();
  await user.keyboard("{ArrowUp}{ArrowUp}{ArrowDown}{ArrowUp}");
  expect(screen.getByRole("radio", { name: "c", checked: true })).toHaveFocus();
});

it("Slider says each step while dragged and saves once, on release, no further than its limit", () => {
  const drag = vi.fn();
  const save = vi.fn();
  render(<Slider label="Radius" value={10} max={100} limit={60} onDrag={drag} onCommit={save} />);
  const slider = screen.getByRole("slider", { name: "Radius" });
  fireEvent.change(slider, { target: { value: "40" } });
  fireEvent.change(slider, { target: { value: "80" } });
  expect(slider).toHaveValue("60");
  expect(save).not.toHaveBeenCalled();
  fireEvent.pointerUp(slider);
  fireEvent.blur(slider);
  expect(drag.mock.calls).toEqual([[40], [60], [null]]);
  expect(save.mock.calls).toEqual([[60]]);
});

it("Section says its state while closed and opens in place", async () => {
  const user = userEvent.setup();
  const Host = () => {
    const [open, setOpen] = useState(false);
    return (
      <Section title="Effects" state="Blur" action={<Button>Reset</Button>} open={open} onToggle={() => setOpen(!open)}>
        <p>Radius</p>
      </Section>
    );
  };
  render(<Host />);
  const line = screen.getByRole("button", { name: "Effects Blur", expanded: false });
  expect(screen.queryByText("Radius")).toBeNull();
  expect(screen.queryByRole("button", { name: "Reset" })).toBeNull();
  await user.click(line);
  expect(screen.getByRole("button", { name: "Effects", expanded: true })).toBeInTheDocument();
  expect(screen.getByRole("region", { name: "Effects" })).toHaveTextContent("Radius");
  expect(screen.getByRole("button", { name: "Reset" })).toBeInTheDocument();
});

it("Switch, Chip and KeyDiamond say what they are", async () => {
  const user = userEvent.setup();
  const [flip, remove] = [vi.fn(), vi.fn()];
  render(
    <>
      <Switch label="Captions" checked={false} onChange={flip} />
      <Chip onRemove={remove} removeLabel="Remove raw.mp4">
        raw.mp4
      </Chip>
      <KeyDiamond label="Scale has keyframes" state="animated" />
    </>,
  );
  await user.click(screen.getByRole("switch", { name: "Captions", checked: false }));
  expect(flip).toHaveBeenCalledWith(true);
  await user.click(screen.getByRole("button", { name: "Remove raw.mp4" }));
  expect(remove).toHaveBeenCalled();
  expect(screen.getByRole("img", { name: "Scale has keyframes" })).toBeInTheDocument();
});

it("a search is emptied by its button or Escape; the next Escape goes on", async () => {
  const user = userEvent.setup();
  const out = vi.fn();
  const Search = () => {
    const [q, set] = useState("");
    return (
      <div onKeyDown={(e) => out(e.key)}>
        <TextField label="Search" value={q} onChange={(e) => set(e.currentTarget.value)} onClear={() => set("")} />
      </div>
    );
  };
  render(<Search />);
  const box = screen.getByRole("searchbox", { name: "Search" });
  await user.type(box, "a");
  await user.click(screen.getByRole("button", { name: "Clear search" }));
  expect(box).toHaveValue("");
  expect(box).toHaveFocus();
  await user.keyboard("b{Escape}");
  expect(box).toHaveValue("");
  expect(out).not.toHaveBeenCalledWith("Escape");
  await user.keyboard("{Escape}");
  expect(out).toHaveBeenCalledWith("Escape");
});

it("the readout stays inside the window, on the pointer's other side when it must", () => {
  const { rerender } = render(
    <PointerReadout x={100} y={100} detail="+0:02">
      0:48
    </PointerReadout>,
  );
  const pill = screen.getByRole("status");
  Object.defineProperties(pill, { offsetWidth: { value: 90 }, offsetHeight: { value: 26 } });
  rerender(<PointerReadout x={100} y={100}>0:48</PointerReadout>);
  expect(pill.style.transform).toBe("translate(118px, 118px)");
  rerender(<PointerReadout x={window.innerWidth - 20} y={window.innerHeight - 5}>0:48</PointerReadout>);
  expect(pill.style.transform).toBe(`translate(${window.innerWidth - 20 - 18 - 90}px, ${window.innerHeight - 5 - 18 - 26}px)`);
});

describe("DialogFrame", () => {
  it("opened from a menu, gives the focus back to what opened the menu", async () => {
    const user = userEvent.setup();
    function Host() {
      const [menu, setMenu] = useState(false);
      const [asked, setAsked] = useState(false);
      return (
        <>
          <Popover
            open={menu}
            onClose={() => setMenu(false)}
            label="Track"
            trigger={
              <button data-popover-trigger aria-expanded={menu} onClick={() => setMenu(true)}>
                More
              </button>
            }
          >
            <Menu label="Track">
              <MenuItem
                onClick={() => {
                  setMenu(false);
                  setAsked(true);
                }}
              >
                Settings…
              </MenuItem>
            </Menu>
          </Popover>
          {asked && (
            <DialogFrame title="Settings" width={300} onClose={() => setAsked(false)}>
              <button>Save</button>
            </DialogFrame>
          )}
        </>
      );
    }
    render(<Host />);
    await user.click(screen.getByRole("button", { name: "More" }));
    await user.click(screen.getByRole("menuitem", { name: "Settings…" }));
    expect(screen.getByRole("button", { name: "Save" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "More" })).toHaveFocus();
  });

  it("opened by a key over a popover, closes the popover, has Escape to itself, and gives the focus back to the trigger", async () => {
    const user = userEvent.setup();
    function Host() {
      const [pop, setPop] = useState(false);
      const [asked, setAsked] = useState(false);
      useEffect(() => {
        const onKey = (e: KeyboardEvent) => e.key === "?" && setAsked(true);
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
      }, []);
      return (
        <>
          <Popover
            open={pop}
            onClose={() => setPop(false)}
            label="Model"
            trigger={
              <button data-popover-trigger aria-expanded={pop} onClick={() => setPop(true)}>
                Model
              </button>
            }
          >
            <button>Opus</button>
          </Popover>
          {asked && (
            <DialogFrame title="Settings" width={300} onClose={() => setAsked(false)}>
              <button>Save</button>
            </DialogFrame>
          )}
        </>
      );
    }
    render(<Host />);
    await user.click(screen.getByRole("button", { name: "Model" }));
    screen.getByRole("button", { name: "Opus" }).focus();
    await user.keyboard("?");
    expect(screen.queryByRole("dialog", { name: "Model" })).toBeNull();
    expect(screen.getByRole("button", { name: "Save" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("button", { name: "Model" })).toHaveFocus();
  });

  function Host({ onClose, alert = false }: { onClose: () => void; alert?: boolean }) {
    const [open, setOpen] = useState(false);
    const [pop, setPop] = useState(false);
    const close = () => (setOpen(false), onClose());
    return (
      <>
        <button onClick={() => setOpen(true)}>Open</button>
        {open && (
          <DialogFrame title="Export" width={400} alert={alert} onClose={close} actions={<Button>Go</Button>}>
            <button hidden>Never seen</button>
            <Popover open={pop} onClose={() => setPop(false)} label="More" trigger={<Button onClick={() => setPop(true)}>More</Button>}>
              <Button>Inside</Button>
            </Popover>
          </DialogFrame>
        )}
      </>
    );
  }

  it("takes the focus, keeps Tab and the editor's keys, and gives the focus back on Escape", async () => {
    const user = userEvent.setup();
    const [closed, editor] = [vi.fn(), vi.fn()];
    window.addEventListener("keydown", editor);
    try {
      render(<Host onClose={closed} />);
      await user.click(screen.getByRole("button", { name: "Open" }));
      expect(screen.getByRole("dialog", { name: "Export" })).toHaveAttribute("aria-modal", "true");
      expect(screen.getByRole("button", { name: "More" })).toHaveFocus();
      await user.tab();
      expect(screen.getByRole("button", { name: "Go" })).toHaveFocus();
      await user.tab();
      expect(screen.getByRole("button", { name: "Close" })).toHaveFocus();
      await user.tab({ shift: true });
      expect(screen.getByRole("button", { name: "Go" })).toHaveFocus();
      await user.keyboard("s");
      (document.activeElement as HTMLElement).blur();
      await user.keyboard("{Delete}");
      expect(editor).not.toHaveBeenCalled();
      await user.keyboard("{Escape}");
      expect(closed).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("button", { name: "Open" })).toHaveFocus();
    } finally {
      window.removeEventListener("keydown", editor);
    }
  });

  it("Escape in a popover opened from it closes the popover only; a click beside it closes it", async () => {
    const user = userEvent.setup();
    const closed = vi.fn();
    render(<Host onClose={closed} alert />);
    await user.click(screen.getByRole("button", { name: "Open" }));
    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "More" }));
    screen.getByRole("button", { name: "Inside" }).focus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("button", { name: "Inside" })).toBeNull();
    expect(closed).not.toHaveBeenCalled();
    fireEvent.pointerDown(screen.getByRole("alertdialog").parentElement!);
    expect(closed).toHaveBeenCalledTimes(1);
  });
});
