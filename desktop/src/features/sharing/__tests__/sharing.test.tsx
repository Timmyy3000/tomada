import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { FeedbackSent, Sharing } from "../../../domain/sharing";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Privacy } from "../../settings/Privacy";
import { SharingNotice } from "../SharingNotice";

beforeEach(() => localStorage.clear());

function setup(start: Partial<Sharing> | null = {}, sent: FeedbackSent = { count: 0 }) {
  const client = new FixtureClient();
  let now: Sharing = { usage: true, feedback: true, told: false, ...start };
  const set = vi.fn(async (patch: Partial<Sharing>) => (now = { ...now, ...patch }));
  if (start) Object.assign(client, { unsupported: () => null, sharing: async () => now, setSharing: set, feedbackSent: async () => sent });
  const store = createEditorStore(client);
  const show = () =>
    render(
      <StoreContext.Provider value={store}>
        <SharingNotice />
        <main>
          <Privacy />
        </main>
      </StoreContext.Provider>,
    );
  return { set, show, client };
}
const band = () => screen.findByRole("complementary", { name: /Tomada counts how it’s used/ });

it("says what is sent before anything is, with both switches, until OK", async () => {
  const user = userEvent.setup();
  const { set, show } = setup();
  const { unmount } = show();
  const at = within(await band());
  await waitFor(() => expect(set).toHaveBeenCalledWith({ told: true }));
  expect(at.getByText(/Nothing is sent before you next start Tomada/)).toBeInTheDocument();

  await user.click(at.getByRole("switch", { name: "Anonymous usage" }));
  expect(set).toHaveBeenLastCalledWith({ usage: false });
  // The same choice in Settings.
  await waitFor(() => expect(within(screen.getByRole("main")).getByRole("switch", { name: "Anonymous usage" })).not.toBeChecked());

  await user.click(at.getByRole("button", { name: "OK" }));
  expect(screen.queryByRole("complementary")).toBeNull();
  unmount();
  show();
  await screen.findByText("Feedback from agents");
  expect(screen.queryByRole("complementary")).toBeNull();
});

it("has told no one while its window can't be seen", async () => {
  const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  const { set, show } = setup();
  show();
  await band();
  expect(set).not.toHaveBeenCalled();
  seen.mockReturnValue("visible");
  document.dispatchEvent(new Event("visibilitychange"));
  await waitFor(() => expect(set).toHaveBeenCalledExactlyOnceWith({ told: true }));
  seen.mockRestore();
});

it("says nothing where nothing is sent", async () => {
  const { set, show } = setup({ off: "test" });
  show();
  expect(await screen.findByText(/test version of Tomada. It sends nothing/)).toBeInTheDocument();
  expect(screen.queryByRole("complementary")).toBeNull();
  expect(set).not.toHaveBeenCalled();
  expect(screen.getByRole("switch", { name: "Anonymous usage" })).toBeDisabled();
  expect(screen.getByRole("switch", { name: "Anonymous usage" })).not.toBeChecked();
});

it("says how many were sent, and where to read them, when the engine doesn't list them", async () => {
  setup({}, { count: 3, file: "C:/x/telemetry/sent.jsonl" }).show();
  expect(await screen.findByText("3 sent. You can read them in C:/x/telemetry/sent.jsonl")).toBeInTheDocument();
  expect(screen.queryByText("None yet.")).toBeNull();
});

it("has nothing to choose for a client that can't send", () => {
  setup(null).show();
  expect(screen.queryByRole("switch")).toBeNull();
});

it("shows what agents sent, and says when a choice wasn't saved", async () => {
  const { show, client } = setup({ told: true }, { count: 1, reports: [{ at: Date.now(), kind: "bug", text: "It answered not_found." }] });
  Object.assign(client, { setSharing: async () => Promise.reject(new Error("no")) });
  show();
  expect(await screen.findByText("Bug, today")).toBeInTheDocument();
  expect(screen.getByText("It answered not_found.")).toBeInTheDocument();
  const main = within(screen.getByRole("main"));
  await userEvent.click(main.getByRole("switch", { name: "Feedback from agents" }));
  expect(await main.findByRole("alert")).toHaveTextContent("wasn’t saved");
  expect(main.getByRole("switch", { name: "Feedback from agents" })).toBeChecked();
});
