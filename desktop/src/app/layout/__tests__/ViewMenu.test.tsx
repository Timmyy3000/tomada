import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { EditorShell } from "../../EditorShell";
import { useLayout } from "../store";
import { installViewCommands } from "../commands";
import { defaultLayout } from "../types";
import { isVisible } from "../model";

vi.setConfig({ testTimeout: 30_000 });

async function setup() {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}

const openView = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(within(screen.getByRole("menubar", { name: "Editor" })).getByRole("menuitem"));
  await user.click(screen.getByRole("menuitem", { name: "View" }));
  return screen.getByRole("menu", { name: "View" });
};

describe("View menu", () => {
  it("shows which panels are visible", async () => {
    const { user } = await setup();
    await openView(user);
    expect(screen.getByRole("menuitemcheckbox", { name: "Media" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("menuitemcheckbox", { name: "Agent" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("menuitemcheckbox", { name: "Properties" })).toHaveAttribute("aria-checked", "false");
  });

  it("shows Properties and hides Media", async () => {
    const { user } = await setup();
    await openView(user);
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Properties" }));
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveAttribute("aria-selected", "true");
    await openView(user);
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Media" }));
    expect(screen.queryByRole("tabpanel", { name: "Media" })).not.toBeInTheDocument();
    await openView(user);
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Media" }));
    expect(screen.getByRole("tabpanel", { name: "Media" })).toBeInTheDocument();
  });

  it("hides Agent off the tab strip like Media, and brings it back", async () => {
    const { user } = await setup();
    await openView(user);
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Agent" }));
    expect(screen.queryByRole("tab", { name: "Agent" })).not.toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveAttribute("aria-selected", "true");
    await openView(user);
    expect(screen.getByRole("menuitemcheckbox", { name: "Agent" })).toHaveAttribute("aria-checked", "false");
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Agent" }));
    expect(screen.getByRole("tab", { name: "Agent" })).toHaveAttribute("aria-selected", "true");
  });

  it("brings Media back when another rail tool is selected", async () => {
    const { store, user } = await setup();
    act(() => store.getState().setRailTool("effects"));
    await openView(user);
    expect(screen.getByRole("menuitemcheckbox", { name: "Media" })).toHaveAttribute("aria-checked", "false");
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Media" }));
    expect(store.getState().railTool).toBe("media");
  });

  it("is keyboard operable and Reset layout restores the default", async () => {
    const { user } = await setup();
    act(() => {
      useLayout.getState().movePanel("properties", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" });
      useLayout.getState().setCollapsed("right", true);
    });
    within(screen.getByRole("menubar", { name: "Editor" })).getByRole("menuitem").focus();
    await user.keyboard("{Enter}");
    screen.getByRole("menuitem", { name: "View" }).focus();
    await user.keyboard("{ArrowRight}");
    // Focus lands in the menu; End jumps to Reset layout.
    await user.keyboard("{End}");
    expect(screen.getByRole("menuitem", { name: "Reset layout" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(useLayout.getState().layout).toEqual(defaultLayout(window.innerWidth));
    expect(screen.queryByRole("menu", { name: "View" })).not.toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Agent" })).toHaveAttribute("aria-selected", "true");
  });

  it("Escape closes the menu and returns focus to View", async () => {
    const { user } = await setup();
    await openView(user);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu", { name: "View" })).not.toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "View" })).toHaveFocus();
  });
});

describe("host view commands", () => {
  it("installs resetLayout, showPanel and hidePanel on window", () => {
    installViewCommands();
    useLayout.getState().movePanel("media", { kind: "column", side: "right" });
    window.__tomadaView!.resetLayout();
    expect(useLayout.getState().layout).toEqual(defaultLayout(window.innerWidth));
    window.__tomadaView!.showPanel("properties");
    expect(isVisible(useLayout.getState().layout, "properties")).toBe(true);
    window.__tomadaView!.hidePanel("properties");
    expect(isVisible(useLayout.getState().layout, "properties")).toBe(false);
  });
});
