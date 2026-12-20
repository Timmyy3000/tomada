import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { App } from "../App";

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
  it("shows files rejected on Home in the Media panel, until dismissed, and not in the next project", async () => {
    render(<App client={clientWithRejection()} />);
    const user = userEvent.setup({ delay: null });
    await screen.findByText("First walkthrough");
    // Drop on Home's window handler; the screen change and the import result arrive together.
    const files = [new File(["x"], "clip.mp4", { type: "video/mp4" }), new File(["x"], "notes.txt", { type: "text/plain" })];
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { files, types: ["Files"], items: [], getData: () => "" };
    await act(async () => {
      window.dispatchEvent(drop);
    });
    expect(await screen.findByText(/wasn't imported/)).toHaveTextContent("notes.txt wasn't imported.");

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/wasn't imported/)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Back to projects" }));
    await user.click(await screen.findByText("First walkthrough"));
    await waitFor(() => expect(screen.getByRole("heading", { name: "First walkthrough" })).toBeInTheDocument());
    expect(screen.queryByText(/wasn't imported/)).not.toBeInTheDocument();
  });
});
