import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { App } from "../App";
import { entries } from "../perf";

vi.setConfig({ testTimeout: 20_000 });

function clipboard() {
  const writeText = vi.fn(async (_t: string) => {});
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  return writeText;
}

describe("performance report for the operator", () => {
  it("is copied from Settings on Home as a plain-text table, and cold start is traced", async () => {
    render(<App client={new FixtureClient()} />);
    // After setup: user-event installs its own clipboard.
    const user = userEvent.setup({ delay: null });
    const writeText = clipboard();
    await screen.findByText("First walkthrough");
    await waitFor(() => expect(entries().some((e) => e.name === "startup.home")).toBe(true));
    await user.click(screen.getByRole("button", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: "Copy performance report" }));
    expect(await screen.findByText("Copied")).toBeInTheDocument();
    const text = writeText.mock.calls[0]![0];
    expect(text).toMatch(/^Tomada performance report/);
    expect(text).toMatch(/startup\.home/);
  });

  it("is copied with Ctrl+Alt+Shift+P in the editor, which says so; opening a project is traced", async () => {
    render(<App client={new FixtureClient()} />);
    // After setup: user-event installs its own clipboard.
    const user = userEvent.setup({ delay: null });
    const writeText = clipboard();
    await user.click(await screen.findByText("First walkthrough"));
    await screen.findByRole("heading", { name: "First walkthrough" });
    await waitFor(() => expect(entries().some((e) => e.name === "project.open")).toBe(true));
    await act(async () => {
      fireEvent.keyDown(window, { key: "P", code: "KeyP", ctrlKey: true, altKey: true, shiftKey: true });
    });
    expect(writeText).toHaveBeenCalledWith(expect.stringMatching(/project\.open/));
    expect(await screen.findByText("Performance report copied.")).toBeInTheDocument();
  });
});
