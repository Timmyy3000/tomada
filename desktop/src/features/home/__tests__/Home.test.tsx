import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Home } from "../Home";
import { classifyFiles, relativeDay } from "../homeLogic";

let store: ReturnType<typeof createEditorStore>;
const renderHome = (client = new FixtureClient()) => {
  store = createEditorStore(client);
  void store.getState().loadHome();
  return render(
    <StoreContext.Provider value={store}>
      <Home />
    </StoreContext.Provider>,
  );
};

describe("Home", () => {
  it("shows the outlined wordmark, not the old text lockup", async () => {
    renderHome();
    const banner = await screen.findByRole("banner");
    expect(within(banner).getByRole("img", { name: "Tomada" })).toBeInTheDocument();
    expect(banner).not.toHaveTextContent("tomada");
  });

  it("says plainly that it is demo mode", async () => {
    renderHome();
    expect(await screen.findByRole("note", { name: /^Demo mode\. .*nothing is saved to disk/ })).toHaveTextContent("Demo mode· sample projects, nothing is saved");
  });

  it("shows the last project large, the rest newest first, and opens with Enter", async () => {
    const user = userEvent.setup();
    renderHome();
    const list = await screen.findByRole("list", { name: "Recent projects" });
    const names = within(list).getAllByRole("listitem").map((li) => li.querySelector(".cardName")?.textContent);
    expect(names.slice(0, 2)).toEqual(["Launch teaser", "Harbor recap"]);
    const last = screen.getByRole("region", { name: "Last project" });
    expect(within(last).getByRole("heading", { name: "First walkthrough" })).toBeInTheDocument();
    expect(last).toHaveTextContent(/Opened /);
    within(last).getByRole("button", { name: "Continue" }).focus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    expect(store.getState().project?.id).toBe("p-walkthrough");
  });

  it("filters recents and Escape clears the search", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByText("Launch teaser");
    const search = screen.getByRole("searchbox", { name: "Search projects" });
    await user.type(search, "launch");
    expect(screen.queryByText("First walkthrough")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear search" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(search).toHaveValue("");
    expect(screen.getByText("First walkthrough")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();
  });

  it("removes a recent and undoes it", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByText("Launch teaser");
    await user.click(screen.getByRole("button", { name: "More for Launch teaser" }));
    await user.click(screen.getByRole("menuitem", { name: "Remove from list" }));
    await waitFor(() => expect(screen.queryByText("Launch teaser")).not.toBeInTheDocument());
    expect(screen.getByText(/Removed “Launch teaser” from the list/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Undo" }));
    expect(await screen.findByText("Launch teaser")).toBeInTheDocument();
  });

  it("menu opens with Shift+F10 and Show in folder is off with a reason in demo", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByText("Launch teaser");
    screen.getByText("Launch teaser").closest("button")!.focus();
    await user.keyboard("{Shift>}{F10}{/Shift}");
    const reveal = screen.getByRole("menuitem", { name: "Show in folder" });
    expect(reveal).toHaveAttribute("aria-disabled", "true");
    expect(reveal).toHaveAccessibleDescription(/not available in demo mode/i);
  });

  it("a missing project offers Locate and explains demo limits", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByText("File not found. Locate");
    await user.click(screen.getByRole("button", { name: "Locate Harbor recap" }));
    expect(screen.getByRole("alert")).toHaveTextContent("needs the Tomada engine");
  });

  it("first run shows the drop-target empty state", async () => {
    renderHome(new FixtureClient({ empty: true }));
    expect(await screen.findByRole("heading", { name: "Drop videos to start" })).toBeInTheDocument();
  });

  it("Open project explains .toma files need the engine in demo", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByText("Launch teaser");
    await user.upload(screen.getByTestId("home-project-input"), new File(["x"], "Other.toma"));
    expect(screen.getByRole("alert")).toHaveTextContent("Opening .toma files needs the Tomada engine.");
  });

  it("mixing a project with media names the rejection", async () => {
    const user = userEvent.setup({ applyAccept: false });
    renderHome();
    await screen.findByText("Launch teaser");
    await user.upload(screen.getByTestId("home-media-input"), [new File(["x"], "a.toma"), new File(["x"], "b.mp4", { type: "video/mp4" })]);
    expect(screen.getByRole("alert")).toHaveTextContent("Open one project or choose media files.");
  });

  describe("new project dialog (23)", () => {
    it("Ctrl+N opens it with a default name and 1080p settings; Escape cancels an untouched draft", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.keyboard("{Control>}n{/Control}");
      const dialog = screen.getByRole("dialog", { name: "New project" });
      expect(within(dialog).getByLabelText("Name")).toHaveValue("Untitled project");
      expect(within(dialog).getByRole("button", { name: /^Canvas size:/ })).toHaveTextContent("1920 × 1080");
      expect(within(dialog).getByText("Follows the current edit")).toBeInTheDocument();
      await user.keyboard("{Escape}");
      expect(screen.queryByRole("dialog", { name: "New project" })).not.toBeInTheDocument();
    });

    it("Escape on a changed draft asks first; Keep editing returns to it", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      await user.type(screen.getByLabelText("Name"), " two");
      await user.keyboard("{Escape}");
      expect(screen.getByRole("alertdialog", { name: "Discard new project?" })).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: "Keep editing" }));
      expect(screen.getByLabelText("Name")).toHaveValue("Untitled project two");
      await waitFor(() => expect(screen.getByLabelText("Name")).toHaveFocus());
      await user.keyboard("{Escape}");
      await user.click(screen.getByRole("button", { name: "Discard" }));
      expect(screen.queryByRole("dialog", { name: "New project" })).not.toBeInTheDocument();
    });

    it("rejects an empty name and a duplicate, keeping the input", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      const input = screen.getByLabelText("Name");
      await user.clear(input);
      await user.click(screen.getByRole("button", { name: "Create project" }));
      expect(screen.getByRole("alert")).toHaveTextContent("Enter a project name.");
      await waitFor(() => expect(input).toHaveFocus());

      await user.type(input, "First walkthrough");
      await user.click(screen.getByRole("button", { name: "Create project" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("Couldn’t create the project. A project with this name is already in this folder.");
      expect(input).toHaveValue("First walkthrough");
    });

    it("swapping a preset with no portrait twin shows it as a custom size", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      await user.click(screen.getByRole("button", { name: /^Canvas size:/ }));
      await user.click(screen.getByRole("option", { name: "3840 × 2160" }));
      await user.click(screen.getByRole("button", { name: "Swap width and height" }));
      expect(screen.getByLabelText("Width in pixels")).toHaveValue("2160");
      expect(screen.getByLabelText("Height in pixels")).toHaveValue("3840");
      expect(screen.getByText("9:16, portrait")).toBeInTheDocument();
    });

    it("Tab goes on from Target duration to Cancel and Create project", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      screen.getByLabelText("Target duration").focus();
      await user.tab();
      expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
      await user.tab();
      expect(screen.getByRole("button", { name: "Create project" })).toHaveFocus();
    });

    it("checks a custom size and a target before creating", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      await user.click(screen.getByRole("button", { name: /^Canvas size:/ }));
      await user.click(screen.getByRole("option", { name: "Custom…" }));
      const width = await screen.findByLabelText("Width in pixels");
      await user.clear(width);
      await user.type(width, "5000");
      await user.type(screen.getByLabelText("Target duration"), "1:3x");
      await user.click(screen.getByRole("button", { name: "Create project" }));
      expect(screen.getAllByRole("alert").map((a) => a.textContent?.trim())).toEqual(["Use 16 to 4096 pixels.", "Enter minutes and seconds, like 01:30."]);
      expect(store.getState().screen).toBe("home");
    });

    it("creates a project with its settings and enters the editor", async () => {
      const user = userEvent.setup();
      renderHome();
      await screen.findByText("Launch teaser");
      await user.click(screen.getByRole("button", { name: "New project" }));
      const input = screen.getByLabelText("Name");
      await user.clear(input);
      await user.type(input, "Fresh cut");
      await user.click(screen.getByRole("button", { name: /^Frame rate:/ }));
      await user.click(screen.getByRole("option", { name: /^25/ }));
      await user.type(screen.getByLabelText("Target duration"), "01:30{Enter}");
      await waitFor(() => expect(store.getState().project?.name).toBe("Fresh cut"));
      expect(store.getState().screen).toBe("editor");
      expect(store.getState().project?.sequence).toMatchObject({ rate: "25", target: 90 });
    });
  });

  it("the gear opens Settings on General (24)", async () => {
    const user = userEvent.setup();
    renderHome();
    await user.click(screen.getByRole("button", { name: "Settings" }));
    expect(store.getState().settings).toBe("general");
  });
});

describe("homeLogic", () => {
  it("classifies files", () => {
    expect(classifyFiles([{ name: "a.mp4", type: "video/mp4" }, { name: "b.mov", type: "" }])).toMatchObject({ kind: "media", count: 2, noun: "videos" });
    expect(classifyFiles([{ name: "a.toma", type: "" }, { name: "b.toma", type: "" }])).toMatchObject({ kind: "invalid" });
    expect(classifyFiles([{ name: "a.toma", type: "" }])).toEqual({ kind: "project" });
  });
  it("formats relative days", () => {
    const now = new Date(2026, 11, 20, 15).getTime();
    expect(relativeDay(now - 3600_000, now)).toBe("Today");
    expect(relativeDay(now - 86_400_000, now)).toBe("Yesterday");
    expect(relativeDay(now - 3 * 86_400_000, now)).toBe("3 days ago");
  });
});
