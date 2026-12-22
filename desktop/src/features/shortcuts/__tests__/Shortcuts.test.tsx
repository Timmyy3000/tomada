import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../../timeline/Timeline";
import { ShortcutsHost } from "../ShortcutsSheet";
import { SHORTCUT_GROUPS } from "../shortcuts";
import { isPlaySpace } from "../../../app/spaceKey";

vi.setConfig({ testTimeout: 20_000 });

/** The host, with a stand-in for what opens it (Help → Keyboard shortcuts runs openShortcuts). */
function renderButton() {
  const store = createEditorStore(new FixtureClient());
  render(
    <StoreContext.Provider value={store}>
      <input aria-label="Search" />
      <button type="button" onClick={() => store.getState().openShortcuts()}>
        Keyboard shortcuts
      </button>
      <ShortcutsHost />
    </StoreContext.Provider>,
  );
  return userEvent.setup({ delay: null });
}

describe("Keyboard shortcuts sheet", () => {
  it("opens from the store and returns focus to the opener on Escape", async () => {
    const user = renderButton();
    const button = screen.getByRole("button", { name: /Keyboard shortcuts/ });
    await user.click(button);
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(within(dialog).getByRole("button", { name: "Close" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(button).toHaveFocus();
  });

  it("opens with ? but not while typing", async () => {
    const user = renderButton();
    const field = screen.getByRole("textbox", { name: "Search" });
    await user.click(field);
    await user.keyboard("?");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(field).toHaveValue("?");

    field.blur();
    fireEvent.keyDown(document.body, { key: "?" });
    expect(screen.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "?" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  // Clicking non-focusable text can leave focus on <body>; editor keys must still not act behind the sheet.
  it("stops keys from reaching the editor when focus has fallen to the page, and Escape still closes", async () => {
    renderButton();
    fireEvent.click(screen.getByRole("button", { name: /Keyboard shortcuts/ }));
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    (document.activeElement as HTMLElement).blur();
    expect(document.activeElement).toBe(document.body);
    const editorKey = vi.fn();
    window.addEventListener("keydown", editorKey);
    try {
      fireEvent.keyDown(document.body, { key: "Delete" });
      fireEvent.keyDown(document.body, { key: "s" });
      expect(editorKey).not.toHaveBeenCalled();
      // The editor's Space handler is a window capture listener registered earlier, so it must check for the modal itself.
      const plays: boolean[] = [];
      const space = (e: KeyboardEvent) => plays.push(isPlaySpace(e));
      window.addEventListener("keydown", space, true);
      fireEvent.keyDown(document.body, { key: " " });
      window.removeEventListener("keydown", space, true);
      expect(plays).toEqual([false]);
      expect(dialog).toBeInTheDocument();
      fireEvent.keyDown(document.body, { key: "Escape" });
      expect(screen.queryByRole("dialog")).toBeNull();
    } finally {
      window.removeEventListener("keydown", editorKey);
    }
  });

  it("keeps Tab inside the sheet", async () => {
    const user = renderButton();
    await user.click(screen.getByRole("button", { name: /Keyboard shortcuts/ }));
    const dialog = screen.getByRole("dialog");
    await user.tab();
    expect(within(dialog).getByRole("region", { name: "Shortcuts" })).toHaveFocus();
    await user.tab();
    expect(within(dialog).getByRole("button", { name: "Close" })).toHaveFocus();
  });

  it("lists every group, with the timeline's shortcuts", async () => {
    const user = renderButton();
    await user.click(screen.getByRole("button", { name: /Keyboard shortcuts/ }));
    const dialog = screen.getByRole("dialog");
    for (const g of SHORTCUT_GROUPS) expect(within(dialog).getByRole("heading", { name: g.title })).toBeInTheDocument();
    expect(within(dialog).getByText("Split at playhead").closest("div")).toHaveTextContent("S");
    expect(within(dialog).getByText("Ctrl+wheel")).toBeInTheDocument();
    expect(within(dialog).getByText("Alt+drag it to the Agent")).toBeInTheDocument();
  });
});

describe("Timeline menu", () => {
  it("has no help paragraph; shortcuts sit on the items and the zoom tooltip", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    expect(screen.getByRole("slider", { name: "Zoom" })).toHaveAttribute("title", "Zoom · Ctrl+scroll");
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    const menu = screen.getByRole("dialog", { name: "Timeline options" });
    expect(menu.querySelector("p")).toBeNull();
    expect(within(menu).getByRole("menuitem", { name: /Fit whole cut/ })).toHaveTextContent("\\");
    expect(menu).not.toHaveTextContent(/Alt-drag|Ctrl \+ scroll/);
  });
});
