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
  await user.click(await screen.findByRole("button", { name: "Continue" }));
  await screen.findByRole("menubar", { name: "Editor" });
  return user;
}
const bar = () => screen.getByRole("menubar", { name: "Editor" });
const name = () => within(bar()).getByRole("menuitem");
const menu = (name: string) => screen.getByRole("menu", { name });
const item = (m: string, name: string | RegExp) => within(menu(m)).getByRole("menuitem", { name });
const labels = (name: string) => [...menu(name).querySelectorAll('[role^="menuitem"]')].map((b) => b.querySelector("span:not([aria-hidden])")?.textContent);
type User = Awaited<ReturnType<typeof editor>>;
/** The project menu, and Edit or View beside it. */
const open = async (user: User, sub?: "Edit" | "View") => {
  await user.click(name());
  if (sub) await user.click(item("Project", sub));
};
/** Alt pressed and let go on its own. */
const alt = () => {
  fireEvent.keyDown(window, { key: "Alt", altKey: true });
  fireEvent.keyUp(window, { key: "Alt" });
};

describe("the project menu", () => {
  it("holds everything the four menus held, with Edit and View beside it", async () => {
    const user = await editor();
    expect(name()).toHaveTextContent("First walkthrough");
    expect(name()).toHaveAttribute("title", "~/Tomada/First walkthrough.toma");
    await open(user);
    expect(labels("Project")).toEqual(["Back to Home", "New project", "Open project", "Project settings", "Export", "Edit", "View", "Help", "Settings"]);
    await user.hover(item("Project", "Edit")); // pointing at one opens it
    expect(labels("Edit")).toEqual(["Undo", "Redo", "Split at playhead", "Split every track", "Trim start to playhead", "Trim end to playhead", "Separate picture and sound", "Group", "Ungroup", "Delete, close the gap", "Delete"]);
    expect(item("Edit", "Split at playhead")).toHaveAttribute("aria-keyshortcuts", "Control+K");
    expect(within(menu("Edit")).getByText("Ctrl+Shift+K")).toBeInTheDocument();
    await user.hover(item("Project", "View"));
    expect(screen.queryByRole("menu", { name: "Edit" })).toBeNull();
    expect(labels("View")).toEqual(["Media", "Chat", "Properties", "History", "Fit timeline", "Expand viewer", "Theme", "Reset layout"]);
    await user.hover(item("Project", "Help"));
    expect(labels("Help")).toEqual(["Set up the chat", "Keyboard shortcuts", "Report a problem"]);
    await user.hover(item("Project", "Settings"));
    expect(screen.queryByRole("menu", { name: "Help" })).toBeNull();
    // The focus was in View: it stays in the menu, so Delete isn't the timeline's.
    expect(item("Project", "Settings")).toHaveFocus();
  });

  it("Alt on its own opens it and closes it again, back where focus was; Alt with another key doesn't", async () => {
    await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    fireEvent.keyDown(window, { key: "Alt", altKey: true });
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    fireEvent.keyUp(window, { key: "Alt" });
    expect(play).toHaveFocus();
    alt();
    // On Edit, so that Enter opens it: on the first line it would leave the project.
    expect(item("Project", "Edit")).toHaveFocus();
    alt();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(play).toHaveFocus();
  });

  it("Alt held through a pointer press (Alt+drag, Alt+click) doesn't open it", async () => {
    await editor();
    fireEvent.keyDown(window, { key: "Alt", altKey: true });
    fireEvent.pointerDown(screen.getByRole("banner"), { altKey: true }); // any press: the guard is window-wide
    fireEvent.keyUp(window, { key: "Alt" });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("Tab leaves it for the next control, and focus given back by Alt doesn't go stale once focus has left", async () => {
    const user = await editor();
    name().focus();
    await user.keyboard("{ArrowDown}");
    expect(menu("Project")).toBeInTheDocument();
    await user.tab();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(bar().contains(document.activeElement)).toBe(false);
    expect(document.activeElement).not.toBe(document.body);
    // Opened with Alt, left by clicking elsewhere; later Escape from the name doesn't jump back to that old control.
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    await user.click(screen.getByRole("button", { name: "Undo" }).parentElement!);
    expect(screen.queryByRole("menu")).toBeNull();
    name().focus();
    await user.keyboard("{Escape}");
    expect(play).not.toHaveFocus();
  });

  it("arrows move through it, right opens Edit and left closes it; Escape closes one level, then gives focus back", async () => {
    const user = await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    await user.keyboard("{Home}{ArrowUp}");
    expect(item("Project", "Settings")).toHaveFocus();
    await user.keyboard("{Home}{ArrowDown}");
    expect(item("Project", "New project")).toHaveFocus();
    item("Project", "Edit").focus();
    await user.keyboard("{ArrowRight}");
    // Undo and Redo are off with nothing to undo, so the first item that can run takes focus.
    expect(item("Edit", "Split at playhead")).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(screen.queryByRole("menu", { name: "Edit" })).toBeNull();
    expect(item("Project", "Edit")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(menu("Edit")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(item("Project", "Edit")).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(play).toHaveFocus();
    // Opened from the name, Escape goes back to the name.
    name().focus();
    await user.keyboard("{Enter}{Escape}");
    expect(name()).toHaveFocus();
  });

  it("Theme stands beside View, with the same keys: each level opens with right and closes with left or Escape", async () => {
    const user = await editor();
    alt();
    item("Project", "View").focus();
    await user.keyboard("{ArrowRight}");
    item("View", /^Theme/).focus();
    expect(item("View", /^Theme/)).toHaveTextContent("Dark");
    await user.keyboard("{ArrowRight}");
    expect(within(menu("Theme")).getByRole("menuitemradio", { name: "Dark" })).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(within(menu("Theme")).getByRole("menuitemradio", { name: "Light" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu", { name: "Theme" })).toBeNull();
    expect(item("View", /^Theme/)).toHaveFocus();
    await user.keyboard("{Enter}{ArrowLeft}{ArrowLeft}");
    expect(screen.queryByRole("menu", { name: "View" })).toBeNull();
    expect(item("Project", "View")).toHaveFocus();
    // Pointing elsewhere in View closes Theme only, and keeps the focus in the menu.
    await user.keyboard("{ArrowRight}");
    await user.hover(item("View", /^Theme/));
    await user.hover(item("View", "Reset layout"));
    expect(screen.queryByRole("menu", { name: "Theme" })).toBeNull();
    expect(item("View", "Reset layout")).toHaveFocus();
  });

  it("Enter runs an item with focus given back first: Keyboard shortcuts, then Escape returns to where you were", async () => {
    const user = await editor();
    const play = screen.getAllByRole("button", { name: /^Play/ })[0]!;
    play.focus();
    alt();
    await user.keyboard("{End}{ArrowUp}{ArrowRight}{ArrowDown}{Enter}");
    expect(screen.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(play).toHaveFocus();
  });

  it("Edit runs the timeline's own commands; Settings opens Settings", async () => {
    const user = await editor();
    // Into the first clips, with the timeline's own arrow key.
    (document.activeElement as HTMLElement | null)?.blur();
    for (let i = 0; i < 15; i++) fireEvent.keyDown(window, { key: "ArrowRight" });
    await open(user, "Edit");
    expect(item("Edit", "Undo")).toBeDisabled();
    await user.click(item("Edit", "Split every track"));
    await open(user, "Edit");
    await waitFor(() => expect(item("Edit", "Undo")).toBeEnabled());
    await user.keyboard("{Escape}");
    await user.click(item("Project", "Settings"));
    expect(screen.getByRole("dialog", { name: "Settings" })).toBeInTheDocument();
  });

  it("View toggles panels and the theme; Ctrl+N opens New project over the editor, and Back to Home leaves", async () => {
    const user = await editor();
    await open(user, "View");
    await user.click(within(menu("View")).getByRole("menuitemcheckbox", { name: "Properties" }));
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveAttribute("aria-selected", "true");
    await open(user, "View");
    await user.hover(item("View", /^Theme/));
    expect(within(menu("Theme")).getByRole("menuitemradio", { name: "Dark" })).toBeChecked();
    // The tick is drawn, and only there.
    const ticked = (m: string) => [...menu(m).querySelectorAll("button")].filter((b) => b.querySelector(".lucide-check")).map((b) => b.textContent);
    expect([ticked("View"), ticked("Theme")]).toEqual([["Media", "Properties"], ["Dark"]]);
    await user.click(within(menu("Theme")).getByRole("menuitemradio", { name: "Light" }));
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
    fireEvent.keyDown(document.body, { key: "n", ctrlKey: true });
    expect(screen.getByRole("dialog", { name: /New project/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(bar()).toBeInTheDocument();
    await open(user);
    await user.click(item("Project", "Back to Home"));
    expect(screen.queryByRole("menubar")).toBeNull();
  });

  it("New project from the editor closes once the project is created, and shows it", async () => {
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

  it("Project settings is a page of Settings: it renames the project and changes its canvas", async () => {
    const user = await editor();
    await open(user);
    await user.click(item("Project", "Project settings"));
    const dialog = screen.getByRole("dialog", { name: "Settings" });
    expect(within(dialog).getByRole("button", { name: "Project" })).toHaveAttribute("aria-current", "page");
    const save = within(dialog).getByRole("button", { name: "Save changes" });
    const name = within(dialog).getByLabelText("Name");
    await user.type(name, " ");
    expect(save).toBeDisabled(); // a trailing space changes nothing
    await user.clear(name);
    await user.type(name, "Renamed cut");
    await user.click(within(dialog).getByRole("button", { name: /^Canvas size:/ }));
    await user.click(screen.getByRole("option", { name: "1080 × 1920" }));
    await user.click(save);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Renamed cut");
    await open(user);
    await user.click(item("Project", "Project settings"));
    const again = screen.getByRole("dialog", { name: "Settings" });
    expect(within(again).getByLabelText("Name")).toHaveValue("Renamed cut");
    expect(within(again).getByRole("button", { name: /^Canvas size:/ })).toHaveTextContent("1080 × 1920");
  });

  it("Project settings says why a size can't be saved, once its field is left", async () => {
    const user = await editor();
    await open(user);
    await user.click(item("Project", "Project settings"));
    const dialog = screen.getByRole("dialog", { name: "Settings" });
    await user.click(within(dialog).getByRole("button", { name: /^Canvas size:/ }));
    await user.click(screen.getByRole("option", { name: "Custom…" }));
    const wide = within(dialog).getByLabelText("Width in pixels");
    await user.clear(wide);
    await user.type(wide, "7");
    expect(within(dialog).queryByRole("alert")).toBeNull(); // not while it is being typed
    await user.tab();
    expect(within(dialog).getByRole("alert")).toHaveTextContent(/^Use 16 to /);
    expect(within(dialog).getByRole("button", { name: "Save changes" })).toBeDisabled();
    await user.type(wide, "20");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Save changes" })).toBeEnabled();
  });

  it("Open project goes Home and asks for the project file", async () => {
    const user = await editor();
    const picked = vi.spyOn(HTMLInputElement.prototype, "click");
    await open(user);
    await user.click(item("Project", "Open project"));
    await waitFor(() => expect(picked.mock.contexts.some((input) => (input as HTMLInputElement).dataset.testid === "home-project-input")).toBe(true));
  });
});
