import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import baseConfig from "../../../src-tauri/tauri.conf.json?raw";
import windowsConfig from "../../../src-tauri/tauri.windows.conf.json?raw";

const win = vi.hoisted(() => {
  const state = { maximized: false, resized: [] as (() => void)[] };
  return {
    state,
    minimize: vi.fn(() => Promise.resolve()),
    close: vi.fn(() => Promise.resolve()),
    toggleMaximize: vi.fn(() => {
      state.maximized = !state.maximized;
      for (const fire of state.resized) fire();
      return Promise.resolve();
    }),
    isMaximized: vi.fn(() => Promise.resolve(state.maximized)),
    unlisten: vi.fn(),
    onResized: vi.fn((handler: () => void) => {
      state.resized.push(handler);
      return Promise.resolve(win.unlisten);
    }),
  };
});
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));

import { WindowControls, isNativeWindows } from "../WindowControls";

const WINDOWS_UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0";
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";

const setHost = ({ tauri, ua }: { tauri: boolean; ua: string }) => {
  if (tauri) (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  else delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue(ua);
};

beforeEach(() => {
  win.state.maximized = false;
  win.state.resized = [];
  vi.clearAllMocks();
});
afterEach(() => {
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  vi.restoreAllMocks();
});

describe("WindowControls", () => {
  it("renders nothing in a plain browser, even on Windows", () => {
    setHost({ tauri: false, ua: WINDOWS_UA });
    const { container } = render(<WindowControls />);
    expect(container).toBeEmptyDOMElement();
    expect(isNativeWindows()).toBe(false);
    expect(win.onResized).not.toHaveBeenCalled();
  });

  it("renders nothing in Tauri on macOS or Linux, which keep the system title bar", () => {
    setHost({ tauri: true, ua: MAC_UA });
    const { container } = render(<WindowControls />);
    expect(container).toBeEmptyDOMElement();
    expect(isNativeWindows()).toBe(false);
  });

  it("names the three buttons and calls the window API", async () => {
    setHost({ tauri: true, ua: WINDOWS_UA });
    const user = userEvent.setup();
    render(<WindowControls />);
    expect(screen.getByRole("group", { name: "Window" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Minimize" }));
    expect(win.minimize).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(win.close).toHaveBeenCalledTimes(1);
  });

  it("toggles between Maximize and Restore as the window resizes", async () => {
    setHost({ tauri: true, ua: WINDOWS_UA });
    const user = userEvent.setup();
    render(<WindowControls />);
    await waitFor(() => expect(win.isMaximized).toHaveBeenCalled());
    await user.click(screen.getByRole("button", { name: "Maximize" }));
    expect(win.toggleMaximize).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole("button", { name: "Restore" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Restore" }));
    expect(await screen.findByRole("button", { name: "Maximize" })).toBeInTheDocument();

    // Maximizing from outside the buttons (Snap, double-click on the drag region) also updates it.
    win.state.maximized = true;
    await act(async () => win.state.resized.forEach((fire) => fire()));
    expect(await screen.findByRole("button", { name: "Restore" })).toBeInTheDocument();
  });

  it("starts maximized when the window already is, and stops listening on unmount", async () => {
    setHost({ tauri: true, ua: WINDOWS_UA });
    win.state.maximized = true;
    const { unmount } = render(<WindowControls />);
    expect(await screen.findByRole("button", { name: "Restore" })).toBeInTheDocument();
    unmount();
    await waitFor(() => expect(win.unlisten).toHaveBeenCalledTimes(1));
  });

  it("is keyboard reachable in order", async () => {
    setHost({ tauri: true, ua: WINDOWS_UA });
    const user = userEvent.setup();
    render(<WindowControls />);
    await user.tab();
    expect(screen.getByRole("button", { name: "Minimize" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: /Maximize|Restore/ })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Close" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(win.close).toHaveBeenCalledTimes(1);
  });
});

describe("Windows window config", () => {
  // Tauri merges platform configs as a JSON Merge Patch, which replaces arrays whole,
  // so the Windows window entry must repeat the base one and only drop decorations.
  it("matches the base window except for decorations", () => {
    const base = JSON.parse(baseConfig).app.windows;
    const windows = JSON.parse(windowsConfig).app.windows;
    expect(windows).toHaveLength(base.length);
    expect(windows[0]).toEqual({ ...base[0], decorations: false });
  });
});
