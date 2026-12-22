import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { App } from "../App";
import { useLayout } from "../layout/store";

vi.setConfig({ testTimeout: 20_000 });

function clientWithRejection() {
  const client = new FixtureClient();
  client.createProjectFromFiles = async () => {
    const project = await client.createProject({ name: "clip", folder: "~/Tomada" });
    return { project, result: { imported: [], rejected: [{ name: "notes.txt", reason: "This isn't a video, audio or image file." }] } };
  };
  return client;
}

describe("starting a project from files", () => {
  it("shows files rejected on Home in the Media panel until dismissed", async () => {
    render(<App client={clientWithRejection()} />);
    const user = userEvent.setup({ delay: null });
    await screen.findByText("First walkthrough");
    // Ordering of the screen change and the result is asserted in the store tests; this checks the panel shows and dismisses it.
    const files = [new File(["x"], "clip.mp4", { type: "video/mp4" }), new File(["x"], "notes.txt", { type: "text/plain" })];
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { files, types: ["Files"], items: [], getData: () => "" };
    await act(async () => {
      window.dispatchEvent(drop);
    });
    expect(await screen.findByText(/wasn't imported/)).toHaveTextContent("notes.txt wasn't imported.");

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/wasn't imported/)).not.toBeInTheDocument();
  });
  it("reopens a collapsed Media panel to show files rejected on Home", async () => {
    useLayout.getState().setCollapsed("left", true);
    render(<App client={clientWithRejection()} />);
    await screen.findByText("First walkthrough");
    const files = [new File(["x"], "clip.mp4", { type: "video/mp4" }), new File(["x"], "notes.txt", { type: "text/plain" })];
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { files, types: ["Files"], items: [], getData: () => "" };
    await act(async () => {
      window.dispatchEvent(drop);
    });
    expect(await screen.findByText(/wasn't imported/)).toBeVisible();
    expect(screen.getByRole("region", { name: "Left panels" })).toBeVisible();
  });
  it("refuses a file dropped in the editor outside the Media panel", async () => {
    const client = new FixtureClient();
    render(<App client={client} />);
    const user = userEvent.setup({ delay: null });
    await user.click(await screen.findByRole("button", { name: "Continue" }));
    await screen.findByRole("menubar", { name: "Editor" });
    for (const type of ["dragover", "drop"]) {
      const e = new Event(type, { bubbles: true, cancelable: true }) as Event & { dataTransfer: { types: string[]; dropEffect: string } };
      e.dataTransfer = { types: ["Files"], dropEffect: "copy" };
      window.dispatchEvent(e);
      expect(e.defaultPrevented).toBe(true);
      expect(e.dataTransfer.dropEffect).toBe("none");
    }
  });
});

describe("the desktop session record", () => {
  it("tells the client which project is shown: the open one in the editor, none on Home", async () => {
    const showing = vi.fn();
    const client = Object.assign(new FixtureClient(), { showing });
    const { unmount } = render(<App client={client} />);
    await screen.findByText("First walkthrough");
    expect(showing).toHaveBeenLastCalledWith(null);
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Continue" }));
    await vi.waitFor(() => expect(showing).toHaveBeenLastCalledWith("p-walkthrough"));
    unmount();
    expect(showing).toHaveBeenLastCalledWith(null);
  });
});
