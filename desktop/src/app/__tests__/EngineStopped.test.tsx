import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EngineStopped } from "../EngineStopped";

/** A demo client standing in for the engine one: it can stop on its own and start again. */
class StoppingClient extends FixtureClient {
  private listeners = new Set<() => void>();
  restarts = 0;
  failNext = false;
  onEngineExit(cb: () => void) {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }
  stop() {
    for (const cb of this.listeners) cb();
  }
  restartEngine = async () => {
    this.restarts++;
    if (this.failNext) {
      this.failNext = false;
      throw new Error("tomada-mcp.exe wasn't found.");
    }
  };
}

async function mount() {
  const client = new StoppingClient();
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <EngineStopped />
    </StoreContext.Provider>,
  );
  return { client, store, user: userEvent.setup() };
}

describe("engine stopped (L16)", () => {
  it("says so at once and stops playback; Restart engine reopens the project and sets the watch up again", async () => {
    const { client, store, user } = await mount();
    expect(screen.queryByRole("alert")).toBeNull();
    act(() => store.setState({ playing: true }));
    act(() => client.stop());
    expect(screen.getByRole("alert")).toHaveTextContent("The engine stopped. Your edits up to now are saved.");
    expect(store.getState().playing).toBe(false);
    const open = vi.spyOn(client, "openProject");
    await user.click(screen.getByRole("button", { name: "Restart engine" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(client.restarts).toBe(1);
    expect(open).toHaveBeenCalledWith("p-walkthrough");
    expect(store.getState().engineEpoch).toBe(1);
    expect(store.getState().screen).toBe("editor");
  });

  it("says why when it doesn't start again, and offers Try again", async () => {
    const { client, user } = await mount();
    client.failNext = true;
    act(() => client.stop());
    await user.click(screen.getByRole("button", { name: "Restart engine" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("The engine didn't start again. tomada-mcp.exe wasn't found.");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(client.restarts).toBe(2);
  });
});
