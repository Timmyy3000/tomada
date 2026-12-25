import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { openPage } from "../../../adapter/host/host";
import { createEditorStore, PROVIDERS_KEY, StoreContext } from "../../../state/store";
import { closeChatSetup, useChatSetup } from "../../chat-setup/store";
import { Home } from "../Home";

vi.mock("../../../adapter/host/host", async (all) => ({ ...(await all<typeof import("../../../adapter/host/host")>()), openPage: vi.fn(async () => undefined) }));

/** The desktop app with no project yet. */
function start() {
  const client = Object.assign(new FixtureClient(), { chatProgram: async () => ({ installed: false, signedIn: null }), listRecents: async () => [] });
  const store = createEditorStore(client);
  const view = render(
    <StoreContext.Provider value={store}>
      <Home />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }), close: view.unmount };
}
const first = () => screen.queryByRole("heading", { name: "What would you like to do first?" });

beforeEach(() => localStorage.clear());
afterEach(() => act(closeChatSetup));

describe("The first start", () => {
  it("asks what to do first until it's skipped, and then never again", async () => {
    const { user, close } = start();
    expect(first()).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Set up" }));
    expect(useChatSetup.getState().from).toEqual({});
    await user.click(screen.getByRole("button", { name: "Skip" }));
    expect(first()).toBeNull();
    expect(screen.getByRole("heading", { name: "Drop videos to start" })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: "Choose files" })).toHaveFocus());
    expect(screen.getByRole("button", { name: "Set up the chat" })).toBeInTheDocument();
    close();
    start();
    expect(first()).toBeNull();
  });

  it("isn't there for someone who has used Tomada before, nor after a film was opened", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: false, codex: false }));
    const { close } = start();
    expect(first()).toBeNull();
    close();
    localStorage.clear();
    const { store } = start();
    expect(first()).toBeInTheDocument();
    await act(() => store.getState().openProject("p-walkthrough"));
    act(() => store.getState().goHome());
    expect(first()).toBeNull();
  });
});

it("is over once the chat was set up", () => {
  const { store } = start();
  act(() => store.getState().chatIsReady("claude"));
  expect(first()).toBeNull();
});

describe("The sample film", () => {
  /** The desktop app with the sample film, which is put there when it is asked for. */
  const withSample = (sampleProject: () => Promise<string>) => {
    const client = Object.assign(new FixtureClient(), { chatProgram: async () => ({ installed: false, signedIn: null }), listRecents: async () => [], sampleProject });
    const store = createEditorStore(client);
    render(
      <StoreContext.Provider value={store}>
        <Home />
      </StoreContext.Provider>,
    );
    return { store, user: userEvent.setup({ delay: null }) };
  };

  it("opens from the first start, and from Home and Help after it", async () => {
    const asked = vi.fn(async () => "p-walkthrough");
    const { store, user } = withSample(asked);
    await user.click(screen.getByRole("button", { name: "Open the sample film" }));
    await waitFor(() => expect(store.getState().project?.id).toBe("p-walkthrough"));
    act(() => store.getState().goHome());
    await user.click(await screen.findByRole("button", { name: "Try the sample film" }));
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    act(() => store.getState().goHome());
    await user.click(screen.getByRole("button", { name: "Help" }));
    await user.click(screen.getByRole("menuitem", { name: "Sample film" }));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(3));
  });

  it("is asked for once, however often it is pressed", async () => {
    let there!: (id: string) => void;
    const asked = vi.fn(() => new Promise<string>((r) => (there = r)));
    const { store } = withSample(asked);
    void store.getState().openSample!();
    void store.getState().openSample!();
    expect(asked).toHaveBeenCalledTimes(1);
    await act(async () => there("p-walkthrough"));
    await waitFor(() => expect(store.getState().screen).toBe("editor"));
    expect(store.getState().busy).toBeNull();
  });

  it("says why when it can't be written", async () => {
    const { user } = withSample(() => Promise.reject(new Error("The sample film couldn’t be written. The disk is full.")));
    await user.click(screen.getByRole("button", { name: "Open the sample film" }));
    expect(await screen.findByText(/The disk is full/)).toBeInTheDocument();
  });
});

describe("Help on Home", () => {
  it("leads to the chat's setup, the shortcuts and our form for a bug", async () => {
    const { user } = start();
    const choose = async (name: string) => {
      await user.click(screen.getByRole("button", { name: "Help" }));
      await user.click(within(screen.getByRole("menu", { name: "Help" })).getByRole("menuitem", { name }));
      expect(screen.queryByRole("menu")).toBeNull();
    };
    await choose("Set up the chat");
    expect(useChatSetup.getState().from).toEqual({});
    await choose("Report a problem");
    expect(openPage).toHaveBeenCalledWith("report");
    await choose("Keyboard shortcuts");
    expect(screen.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
  });
});
