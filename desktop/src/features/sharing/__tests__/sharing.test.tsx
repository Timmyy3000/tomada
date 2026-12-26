import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { FeedbackSent, Sharing } from "../../../domain/sharing";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Privacy } from "../../settings/Privacy";
import { forgetRead, SharingNotice } from "../SharingNotice";

beforeEach(() => {
  vi.useFakeTimers();
  localStorage.clear();
  forgetRead();
});
afterEach(() => void vi.useRealTimers());

/** An engine that keeps what is chosen. `told` is only what was sent of it. */
function engine(start: Partial<Sharing> = {}) {
  let now: Sharing = { usage: true, feedback: true, told: false, ...start };
  return { read: vi.fn(async () => now), set: vi.fn(async (patch: Partial<Sharing>) => (now = { ...now, ...patch })), now: () => now };
}
/** A start of the app on that engine. */
async function start(e = engine(), sent: FeedbackSent = { count: 0 }, dialog = false) {
  const client = new FixtureClient();
  Object.assign(client, { unsupported: () => null, sharing: () => e.read(), setSharing: (p: Partial<Sharing>) => e.set(p), feedbackSent: async () => ({ ...sent }) });
  const store = createEditorStore(client);
  const page = render(
    <StoreContext.Provider value={store}>
      <main>
        <button type="button">Choose files</button>
        <Privacy />
      </main>
      <SharingNotice />
      {dialog && <div role="dialog" />}
    </StoreContext.Provider>,
  );
  await pass(0);
  return { ...e, store, page };
}
const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
const band = () => screen.queryByRole("complementary", { name: /Tomada counts how it’s used/ });
const usage = (of: HTMLElement) => within(of).getByRole("switch", { name: "Anonymous usage" });
const settings = () => screen.getByRole("main");
const told = (e: { set: ReturnType<typeof engine>["set"] }) => e.set.mock.calls.filter(([p]) => p.told).length;

it("says what is sent before anything is, and that it was seen once it stood a while", async () => {
  const e = await start();
  expect(band()).toHaveTextContent("Nothing is sent before you next start Tomada.");
  expect(screen.getByRole("status")).toHaveTextContent("Tomada counts how it’s used");
  await pass(2000);
  expect(told(e)).toBe(0);
  await pass(2000);
  expect(told(e)).toBe(1);
  // This start stays the one before the next.
  expect(band()).toHaveTextContent("Nothing is sent before you next start Tomada.");
  await pass(60_000);
  expect(told(e)).toBe(1);
});

it("has told no one from under a dialog, in a window out of sight, or on the way to a film", async () => {
  const under = await start(engine(), { count: 0 }, true);
  await pass(10_000);
  expect(told(under)).toBe(0);
  under.page.unmount();
  const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  const hidden = await start();
  await pass(10_000);
  expect(told(hidden)).toBe(0);
  seen.mockRestore();
  await pass(1000);
  hidden.page.unmount(); // a film opened after a second of Home
  await pass(10_000);
  expect(told(hidden)).toBe(0);
});

it("stays until OK, also after a restart, which no longer promises that nothing is sent", async () => {
  const e = engine();
  (await start(e)).page.unmount();
  await pass(0);
  await e.set({ told: true });
  const again = await start(e);
  expect(band()).toBeInTheDocument();
  expect(band()).not.toHaveTextContent("Nothing is sent before");
  fireEvent.click(within(band()!).getByRole("button", { name: "OK" }));
  await pass(1);
  expect(band()).toBeNull();
  expect(screen.getByRole("button", { name: "Choose files" })).toHaveFocus();
  again.page.unmount();
  forgetRead();
  await start(e);
  expect(band()).toBeNull();
});

it("says it again when the engine never heard, or forgot, that it was read", async () => {
  const e = engine();
  e.set.mockImplementation(async () => Promise.reject(new Error("busy")));
  const first = await start(e);
  fireEvent.click(within(band()!).getByRole("button", { name: "OK" }));
  await pass(1);
  expect(band()).toBeNull();
  // Nothing the person could do about it.
  expect(screen.queryByRole("alert")).toBeNull();
  first.page.unmount();
  forgetRead();
  await start(e);
  expect(band()).toBeInTheDocument();
});

it("turns a switch at once, in both places, and sends the last word last", async () => {
  const e = await start(engine({ told: true }));
  fireEvent.click(usage(band()!));
  expect(usage(settings())).not.toBeChecked();
  fireEvent.click(usage(settings()));
  await pass(0);
  expect(e.set.mock.calls).toEqual([[{ usage: false }], [{ usage: true }]]);
  expect(usage(band()!)).toBeChecked();
});

it("shows what the engine has when its answer didn't come", async () => {
  const kept = engine({ told: true });
  const save = kept.set.getMockImplementation()!;
  kept.set.mockImplementation(async (p) => {
    await save(p);
    throw new Error("timed out");
  });
  await start(kept);
  fireEvent.click(usage(settings()));
  await pass(0);
  expect(usage(settings())).not.toBeChecked();
  expect(within(settings()).getByRole("alert")).toHaveTextContent("The switches show how it is now");
});

it("lets Tomada close only once a choice is with the engine", async () => {
  const e = engine({ told: true });
  let answer!: () => void;
  e.set.mockImplementation((p) => new Promise((done) => (answer = () => done({ usage: true, feedback: true, told: true, ...p }))));
  const { store } = await start(e);
  fireEvent.click(usage(settings()));
  let closed = false;
  void store.getState().settle().then(() => (closed = true));
  await pass(1000);
  expect(closed).toBe(false);
  answer();
  await pass(0);
  expect(closed).toBe(true);
});

it("says when it can't be read, and is there again by itself", async () => {
  const e = engine({ told: true });
  const answer = e.read.getMockImplementation()!;
  e.read.mockImplementation(async () => Promise.reject(new Error("exited")));
  await start(e);
  expect(screen.getByRole("alert")).toHaveTextContent("couldn’t read");
  expect(band()).toBeNull();
  e.read.mockImplementation(answer);
  await pass(5000);
  expect(usage(settings())).toBeChecked();
  expect(band()).toBeInTheDocument();
});

it("says nothing where nothing is sent", async () => {
  const e = await start(engine({ off: "test" }));
  expect(screen.getByText(/test version of Tomada. It sends nothing/)).toBeInTheDocument();
  expect(band()).toBeNull();
  await pass(10_000);
  expect(told(e)).toBe(0);
  expect(usage(settings())).toBeDisabled();
  expect(usage(settings())).not.toBeChecked();
});

it("shows what agents sent, or how many and where to read them", async () => {
  const listed = await start(engine(), { count: 1, reports: [{ at: Date.now(), kind: "idea", text: "One fade for all.", not: "waits" }, { at: Date.now(), kind: "bug", text: "It answered not_found." }] });
  expect(screen.getByText("Bug, today")).toBeInTheDocument();
  expect(screen.getByText("Idea, today, not sent yet")).toBeInTheDocument();
  expect(screen.getByText("It answered not_found.")).toBeInTheDocument();
  listed.page.unmount();
  await start(engine(), { count: 3, file: "C:/x/telemetry/sent.jsonl" });
  expect(screen.getByText("3 sent. You can read them in C:/x/telemetry/sent.jsonl")).toBeInTheDocument();
});

it("says that what waits goes with feedback turned off, and shows it gone", async () => {
  const e = engine({ told: true });
  const list: FeedbackSent = { count: 0, reports: [{ at: Date.now(), kind: "idea", text: "One fade for all.", not: "waits" }] };
  const save = e.set.getMockImplementation()!;
  e.set.mockImplementation(async (p) => {
    if (p.feedback === false) list.reports = [];
    return save(p);
  });
  await start(e, list);
  expect(screen.getByText(/deleted when you turn feedback off/)).toBeInTheDocument();
  fireEvent.click(within(settings()).getByRole("switch", { name: "Feedback from agents" }));
  await pass(0);
  expect(screen.queryByText("One fade for all.")).toBeNull();
  expect(screen.getByText("None yet.")).toBeInTheDocument();
});

it("has nothing to choose for a client that sends nothing", async () => {
  const store = createEditorStore(new FixtureClient());
  render(
    <StoreContext.Provider value={store}>
      <SharingNotice />
      <Privacy />
    </StoreContext.Provider>,
  );
  await pass(0);
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByRole("status")).toBeNull();
});
