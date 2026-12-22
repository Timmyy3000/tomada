import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ClientContext } from "../../adapter";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EditorShell } from "../EditorShell";
import { useLayout } from "../layout/store";

vi.setConfig({ testTimeout: 20_000 });

let store: ReturnType<typeof createEditorStore>;

beforeEach(async () => {
  const client = new FixtureClient();
  store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <ClientContext.Provider value={client}>
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>
    </ClientContext.Provider>,
  );
});

const panel = () => document.getElementById("left-panels")!;
const railMedia = () => screen.getByRole("button", { name: "Media" });
const collapseButton = () => screen.getByRole("button", { name: /^(Hide|Open) left panel$/ });
const search = () => screen.getByRole("searchbox", { name: "Search media", hidden: true });
const shell = () => panel().parentElement!;
/** Hidden Media takes no column and no gutter (the patch's .mediaHidden, here driven by CSS variables). */
const mediaHidden = () => shell().style.getPropertyValue("--media-width") === "0px" && shell().style.getPropertyValue("--media-gutter") === "0px";

describe("collapsing the Media panel", () => {
  it("closes from the button in the top bar, which opens it again", async () => {
    const user = userEvent.setup();
    expect(panel()).toBeVisible();
    await user.click(collapseButton());
    expect(panel()).not.toBeVisible();
    expect(useLayout.getState().layout.left.collapsed).toBe(true);
    expect(railMedia()).toHaveAttribute("aria-expanded", "false");
    expect(collapseButton()).toHaveFocus();
    expect(mediaHidden()).toBe(true);
  });

  it("reopens from the rail's Media button and moves focus into the panel", async () => {
    const user = userEvent.setup();
    await user.click(collapseButton());
    railMedia().focus();
    await user.keyboard("{Enter}");
    expect(panel()).toBeVisible();
    expect(railMedia()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("tab", { name: "Media" })).toHaveFocus();
    expect(mediaHidden()).toBe(false);
  });

  it("the rail's Media button also closes an open panel: a click leaves no focus behind, the keyboard keeps it", async () => {
    const user = userEvent.setup();
    await user.click(railMedia());
    expect(panel()).not.toBeVisible();
    expect(railMedia()).toHaveAttribute("aria-expanded", "false");
    expect(document.body).toHaveFocus();
    railMedia().focus();
    await user.keyboard("{Enter}");
    expect(screen.getByRole("tab", { name: "Media" })).toHaveFocus();
    railMedia().focus();
    await user.keyboard("{Enter}");
    expect(panel()).not.toBeVisible();
    expect(railMedia()).toHaveFocus();
  });

  it("keeps the search text and filtered list through collapse and reopen", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Search media" }));
    await user.type(search(), "beach");
    expect(within(panel()).getAllByRole("option")).toHaveLength(1);
    await user.click(collapseButton());
    await user.click(railMedia());
    expect(search()).toHaveValue("beach");
    expect(within(panel()).getAllByRole("option")).toHaveLength(1);
  });

  it("keeps the panel's state behind another rail tool too", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Search media" }));
    await user.type(search(), "street");
    await user.click(screen.getByRole("button", { name: "Captions" }));
    expect(screen.queryByRole("searchbox", { name: "Search media" })).toBeNull();
    await user.click(railMedia());
    expect(panel()).toBeVisible();
    expect(search()).toHaveValue("street");
  });

  it("shows Effects in Media's place from the wand, and Media comes back as it was (17A)", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Search media" }));
    await user.type(search(), "street");
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(screen.getByRole("tab", { name: "Effects" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Search effects" })).toBeVisible();
    expect(screen.queryByRole("searchbox", { name: "Search media" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Import" })).toBeNull();
    await user.click(railMedia());
    expect(screen.getByRole("tab", { name: "Media" })).toBeVisible();
    expect(search()).toHaveValue("street");
  });

  it("shows Captions in Media's place from the rail, and Media comes back as it was (18A)", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Search media" }));
    await user.type(search(), "street");
    await user.click(screen.getByRole("button", { name: "Captions" }));
    expect(screen.getByRole("tab", { name: "Captions" })).toBeVisible();
    expect(screen.queryByRole("searchbox", { name: "Search media" })).toBeNull();
    await user.click(railMedia());
    expect(screen.getByRole("tab", { name: "Media" })).toBeVisible();
    expect(search()).toHaveValue("street");
  });

  it("scrolls to a source picked while collapsed, and leaves the offset alone otherwise", async () => {
    const user = userEvent.setup();
    const scrolled = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled(this.getAttribute("data-asset-id"));
    };
    try {
      act(() => store.getState().selectAsset("m-street"));
      expect(scrolled).toHaveBeenCalledWith("m-street");
      scrolled.mockClear();
      // Same selection across collapse and reopen: the restored offset stays.
      await user.click(collapseButton());
      await user.click(railMedia());
      expect(scrolled).not.toHaveBeenCalled();

      await user.click(collapseButton());
      act(() => store.getState().selectAsset("m-product"));
      expect(scrolled).not.toHaveBeenCalled();
      await user.click(railMedia());
      expect(scrolled).toHaveBeenCalledTimes(1);
      expect(scrolled).toHaveBeenCalledWith("m-product");
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  it("collapses together with the right dock and reopens each on its own", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Collapse right panel" }));
    await user.click(collapseButton());
    expect(mediaHidden()).toBe(true);
    expect(shell().style.getPropertyValue("--dock-width")).toBe("0px");
    // The dock stays mounted (hidden) so the agent panel keeps its state.
    expect(screen.queryByRole("complementary", { name: "Right panels" })).not.toBeInTheDocument();
    expect(panel()).not.toBeVisible();

    await user.click(screen.getByRole("button", { name: "Open right panel" }));
    expect(screen.getByRole("complementary", { name: "Right panels" })).toBeVisible();
    expect(panel()).not.toBeVisible();
    await user.click(railMedia());
    expect(panel()).toBeVisible();
  });
});
