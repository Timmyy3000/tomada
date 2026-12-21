import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { App } from "../App";

vi.setConfig({ testTimeout: 20_000 });

async function editor() {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  render(<App client={new FixtureClient()} />);
  const user = userEvent.setup({ delay: null });
  await user.click(await screen.findByText("First walkthrough"));
  await screen.findByRole("menubar", { name: "Editor" });
  return user;
}
const bar = () => screen.getByRole("menubar", { name: "Editor" });
const top = (name: string) => within(bar()).getByRole("menuitem", { name });
const menu = (name: string) => screen.getByRole("menu", { name });
const labels = (name: string) => [...menu(name).querySelectorAll('[role^="menuitem"]')].map((b) => b.querySelector("span")?.textContent);
/** Alt pressed and let go on its own. */
const alt = () => {
  fireEvent.keyDown(window, { key: "Alt", altKey: true });
  fireEvent.keyUp(window, { key: "Alt" });
};

describe("editor menu bar (24H–L)", () => {
  it("has File, Edit, View and Help, with the approved items", async () => {
    const user = await editor();
    expect(within(bar()).getAllByRole("menuitem").map((b) => b.textContent)).toEqual(["File", "Edit", "View", "Help"]);
    await user.click(top("File"));
    expect(labels("File")).toEqual(["New project…", "Open project…", "Project settings…", "Export…", "Back to Home"]);
    await user.hover(top("Edit")); // with a menu open, pointing at another title opens that one
    expect(labels("Edit")).toEqual(["Undo", "Redo", "Split at playhead", "Split all eligible tracks", "Trim start to playhead", "Trim end to playhead", "Ripple delete", "Settings…"]);
    expect(within(menu("Edit")).getByRole("menuitem", { name: /Split at playhead/ })).toHaveAttribute("aria-keyshortcuts", "Control+K");
    expect(within(menu("Edit")).getByText("Ctrl + Shift + K")).toBeInTheDocument();
    await user.hover(top("View")); // with a menu open, pointing at another title opens that one
    expect(labels("View")).toEqual(["Media", "Agent", "Properties", "Fit timeline", "Reset layout"]);
    await user.hover(top("Help")); // with a menu open, pointing at another title opens that one
    expect(labels("Help")).toEqual(["Keyboard shortcuts"]);
  });

  it("Alt on its own enters the bar and leaves it again, back where focus was; Alt with another key doesn't", async () => {
    await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    fireEvent.keyDown(window, { key: "Alt", altKey: true });
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    fireEvent.keyUp(window, { key: "Alt" });
    expect(play).toHaveFocus();
    alt();
    expect(top("File")).toHaveFocus();
    alt();
    expect(play).toHaveFocus();
  });

  it("Alt held through a pointer press (Alt+drag, Alt+click) doesn't enter the bar", async () => {
    await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    fireEvent.keyDown(window, { key: "Alt", altKey: true });
    fireEvent.pointerDown(screen.getByRole("heading", { level: 1 }), { altKey: true }); // any press: the guard is window-wide
    fireEvent.keyUp(window, { key: "Alt" });
    expect(top("File")).not.toHaveFocus();
  });

  it("Tab leaves the bar for the next control, and focus given back by Alt doesn't go stale once focus has left", async () => {
    const user = await editor();
    // Into the bar with Tab, not Alt: Tab goes on past it.
    top("File").focus();
    await user.keyboard("{ArrowDown}");
    expect(menu("File")).toBeInTheDocument();
    await user.tab();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(bar().contains(document.activeElement)).toBe(false);
    expect(document.activeElement).not.toBe(document.body);
    // Shift+Tab from a later title, or from its open menu, goes back along the bar (L17); from File it leaves the bar.
    top("File").focus();
    await user.keyboard("{ArrowRight}{ArrowRight}");
    expect(top("View")).toHaveFocus();
    await user.tab({ shift: true });
    expect(top("Edit")).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(menu("Edit")).toBeInTheDocument();
    await user.tab({ shift: true });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(top("File")).toHaveFocus();
    await user.tab({ shift: true });
    expect(bar().contains(document.activeElement)).toBe(false);
    expect(document.activeElement).not.toBe(document.body);
    // Into the bar with Alt, out by clicking elsewhere; later Escape from the bar doesn't jump back to that old control.
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    expect(top("File")).toHaveFocus();
    await user.click(screen.getByRole("heading", { level: 1 }));
    top("File").focus();
    await user.keyboard("{Escape}");
    expect(play).not.toHaveFocus();
  });

  it("arrows move along the bar and through a menu; Escape closes one level, then gives focus back", async () => {
    const user = await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    await user.keyboard("{ArrowDown}");
    expect(menu("File")).toBeInTheDocument();
    expect(within(menu("File")).getByRole("menuitem", { name: "New project…" })).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(within(menu("File")).getByRole("menuitem", { name: "Back to Home" })).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    // Undo and Redo are off with nothing to undo, so the first item that can run takes focus.
    expect(within(menu("Edit")).getByRole("menuitem", { name: "Split at playhead" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(top("Edit")).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(top("File")).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(play).toHaveFocus();
  });

  it("Enter runs an item with focus given back first: Help → Keyboard shortcuts, then Escape returns to where you were", async () => {
    const user = await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    await user.keyboard("{ArrowLeft}{Enter}{Enter}");
    expect(screen.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(play).toHaveFocus();
  });

  it("Edit runs the timeline's own commands and opens Settings", async () => {
    const user = await editor();
    // Into the first clips, with the timeline's own arrow key.
    (document.activeElement as HTMLElement | null)?.blur();
    for (let i = 0; i < 15; i++) fireEvent.keyDown(window, { key: "ArrowRight" });
    await user.click(top("Edit"));
    expect(within(menu("Edit")).getByRole("menuitem", { name: "Undo" })).toBeDisabled();
    await user.click(within(menu("Edit")).getByRole("menuitem", { name: "Split all eligible tracks" }));
    await user.click(top("Edit"));
    await waitFor(() => expect(within(menu("Edit")).getByRole("menuitem", { name: "Undo" })).toBeEnabled());
    await user.keyboard("{Escape}");
    await user.click(top("Edit"));
    await user.click(within(menu("Edit")).getByRole("menuitem", { name: "Settings…" }));
    expect(screen.getByRole("dialog", { name: "Settings" })).toBeInTheDocument();
  });

  it("View toggles panels; File → New project… opens the dialog over the editor, and Back to Home leaves", async () => {
    const user = await editor();
    await user.click(top("View"));
    await user.click(within(menu("View")).getByRole("menuitemcheckbox", { name: "Properties" }));
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(document.body, { key: "n", ctrlKey: true });
    expect(screen.getByRole("dialog", { name: /New project/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(bar()).toBeInTheDocument();
    await user.click(top("File"));
    await user.click(within(menu("File")).getByRole("menuitem", { name: "Back to Home" }));
    expect(screen.queryByRole("menubar")).toBeNull();
  });

  it("New project… from the editor closes once the project is created, and shows it", async () => {
    const user = await editor();
    fireEvent.keyDown(document.body, { key: "n", ctrlKey: true });
    const dialog = screen.getByRole("dialog", { name: /New project/ });
    const name = within(dialog).getByLabelText("Name");
    await user.clear(name);
    await user.type(name, "Second cut");
    await user.click(within(dialog).getByRole("button", { name: "Create project" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: /New project/ })).toBeNull());
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Second cut");
    expect(bar()).toBeInTheDocument();
  });

  it("File → Project settings… renames the project and changes its canvas; Save changes waits for a change (23)", async () => {
    const user = await editor();
    await user.click(top("File"));
    await user.click(within(menu("File")).getByRole("menuitem", { name: "Project settings…" }));
    const dialog = screen.getByRole("dialog", { name: "Project settings" });
    const save = within(dialog).getByRole("button", { name: "Save changes" });
    expect(save).toBeDisabled();
    const name = within(dialog).getByLabelText("Name");
    await user.type(name, " ");
    expect(save).toBeDisabled(); // a trailing space changes nothing
    await user.clear(name);
    await user.type(name, "Renamed cut");
    await user.click(within(dialog).getByRole("button", { name: /^Canvas size:/ }));
    await user.click(screen.getByRole("option", { name: "1080 × 1920" }));
    await user.click(save);
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Project settings" })).toBeNull());
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Renamed cut");
    await user.click(top("File"));
    await user.click(within(menu("File")).getByRole("menuitem", { name: "Project settings…" }));
    const again = screen.getByRole("dialog", { name: "Project settings" });
    expect(within(again).getByLabelText("Name")).toHaveValue("Renamed cut");
    expect(within(again).getByRole("button", { name: /^Canvas size:/ })).toHaveTextContent("1080 × 1920");
  });

  it("File → Open project… goes Home and asks for the project file", async () => {
    const user = await editor();
    const picked = vi.spyOn(HTMLInputElement.prototype, "click");
    await user.click(top("File"));
    await user.click(within(menu("File")).getByRole("menuitem", { name: "Open project…" }));
    await waitFor(() => expect(picked.mock.contexts.some((input) => (input as HTMLInputElement).dataset.testid === "home-project-input")).toBe(true));
  });
});
