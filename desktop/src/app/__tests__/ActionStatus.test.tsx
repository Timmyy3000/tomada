import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { FADE_MS, STATUS_MS } from "../ActionStatus";
import { EditorShell } from "../EditorShell";

vi.setConfig({ testTimeout: 30_000 });

beforeEach(() => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(900);
  return () => vi.restoreAllMocks();
});

const RAW = `ops[1]: "DocsydeRelaunch.mp4" has 6 audio channels and only mono and stereo can be placed; there is no downmix, so make a stereo copy of the file and import that. Nothing was committed; branch "main" is still at revision 0`;

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  return { store };
}

const status = () => screen.getByTestId("action-status");

describe("Action status (decision 0037)", () => {
  it("sits in the top bar after the save state and Undo, before the spacer, never at the bottom", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    const el = status();
    expect(el).toHaveTextContent("Deleted street.mov");
    const header = el.closest("header")!;
    expect(header).not.toBeNull();
    const kids = Array.from(header.children);
    const save = kids.findIndex((k) => /Not saved to disk|Saved/.test(k.textContent ?? ""));
    // Save state, then the top-bar Undo, then the action status.
    expect(kids.indexOf(el)).toBe(save + 2);
    // The spacer follows, so the controls on the right keep their places.
    expect(kids[kids.indexOf(el) + 1]!.getAttribute("data-tauri-drag-region")).not.toBeNull();
    // Nothing is shown over the timeline any more.
    expect(screen.getByRole("region", { name: "Timeline" }).parentElement!.querySelectorAll(":scope > [role=status]")).toHaveLength(0);
  });

  it("offers Undo for an edit", async () => {
    const { store } = await setup();
    const user = userEvent.setup({ delay: null });
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    await user.click(within(status()).getByRole("button", { name: "Undo" }));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(true);
  });

  it("says an engine refusal in plain words and keeps the engine's text behind Details", async () => {
    const client = new FixtureClient();
    client.applyEdit = async () => {
      throw Object.assign(new Error(RAW), { code: "invalid_op" });
    };
    const { store } = await setup(client);
    const user = userEvent.setup({ delay: null });
    vi.spyOn(console, "warn").mockImplementation(() => {});
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(status()).toHaveTextContent("DocsydeRelaunch.mp4 can't be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
    expect(status()).not.toHaveTextContent(/revision|ops\[/);
    expect(within(status()).queryByRole("button", { name: "Undo" })).toBeNull();
    const details = within(status()).getByRole("button", { name: "Details" });
    expect(details).toHaveAttribute("aria-expanded", "false");
    await user.click(details);
    expect(details).toHaveAttribute("aria-expanded", "true");
    const dialog = screen.getByRole("dialog", { name: "Details from the engine" });
    // The whole plain sentence, then the engine's own words.
    expect(dialog).toHaveTextContent("DocsydeRelaunch.mp4 can't be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
    expect(dialog).toHaveTextContent(RAW);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Details from the engine" })).toBeNull();
  });

  it("fades out after a few seconds, and stays while Details are open", async () => {
    vi.useFakeTimers();
    try {
      const client = new FixtureClient();
      client.applyEdit = async () => {
        throw Object.assign(new Error(RAW), { code: "invalid_op" });
      };
      const { store } = await setup(client);
      vi.spyOn(console, "warn").mockImplementation(() => {});
      await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "x"));
      act(() => within(status()).getByRole("button", { name: "Details" }).click());
      act(() => vi.advanceTimersByTime(STATUS_MS + FADE_MS + 100));
      expect(store.getState().toast).not.toBeNull();
      act(() => within(status()).getByRole("button", { name: "Details" }).click());
      act(() => vi.advanceTimersByTime(STATUS_MS));
      expect(status().firstElementChild).toHaveAttribute("data-leaving");
      act(() => vi.advanceTimersByTime(FADE_MS));
      expect(store.getState().toast).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
  it("fades the next status after Undo removed one under the pointer", async () => {
    vi.useFakeTimers();
    try {
      const { store } = await setup();
      await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted"));
      fireEvent.pointerEnter(status());
      await act(async () => within(status()).getByRole("button", { name: "Undo" }).click());
      expect(store.getState().toast).toBeNull();
      await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted again"));
      expect(store.getState().toast).not.toBeNull();
      act(() => vi.advanceTimersByTime(STATUS_MS));
      act(() => vi.advanceTimersByTime(FADE_MS + 100));
      expect(store.getState().toast).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
