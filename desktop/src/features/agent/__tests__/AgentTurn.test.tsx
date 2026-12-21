import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { demoAgentTurn } from "../../../adapter/fixtures";
import { createEditorStore, StoreContext } from "../../../state/store";
import { AgentPanel } from "../AgentPanel";

vi.setConfig({ testTimeout: 20_000 });

async function setup() {
  const store = createEditorStore(new FixtureClient({ agentTurn: demoAgentTurn(), transcribeTick: 1 }));
  await store.getState().openProject("p-walkthrough");
  const user = userEvent.setup({ delay: null });
  render(
    <StoreContext.Provider value={store}>
      <AgentPanel />
    </StoreContext.Provider>,
  );
  await user.type(screen.getByRole("textbox", { name: "Request" }), "Move the demo to 00:12{Enter}");
  return { store, user };
}

describe("an agent turn in the panel", () => {
  it("streams the turn, asks before acting, and ends with what landed", async () => {
    const { user } = await setup();
    // Working: the state line, and Stop in place of Send.
    expect(screen.getByText("Thinking")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Send" })).not.toBeInTheDocument();

    const ask = await screen.findByRole("group", { name: "Read a file outside the workspace" });
    expect(ask).toHaveTextContent("C:/Users/me/Desktop/launch-script.txt");
    expect(screen.getByText("Waiting for your answer")).toBeInTheDocument();
    await user.click(within(ask).getByRole("button", { name: "Allow" }));
    expect(ask).toHaveTextContent("Allowed");

    expect(await screen.findByText("1 edit on the timeline")).toBeInTheDocument();
    expect(screen.getByText("Moving the screen recording to 00:12. Moved the demo 4 seconds earlier. Captions and music are unchanged.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["timeline read", "Editing the cut"]);
  });

  it("stops a turn, and leaves the question it was waiting on declined", async () => {
    const { user } = await setup();
    const ask = await screen.findByRole("group", { name: "Read a file outside the workspace" });
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(await screen.findByText("Stopped")).toBeInTheDocument();
    expect(ask).toHaveTextContent("Declined");
    expect(screen.queryByText("1 edit on the timeline")).not.toBeInTheDocument();
  });
});
