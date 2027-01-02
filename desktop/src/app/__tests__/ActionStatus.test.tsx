import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { Capability, ExportProgress } from "../../adapter/client";
import { EngineError } from "../../adapter/engine/mcp";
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

/** Exports in an engine of its own, so edits go on and the export can be cancelled. */
class BackgroundClient extends FixtureClient {
  override readonly backgroundExport = true;
  override unsupported(cap: Capability) {
    return cap === "export" ? null : super.unsupported(cap);
  }
  progress: ((p: ExportProgress) => void) | undefined;
  override exportVideo(_id: string, options?: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void }) {
    this.progress = options?.onProgress;
    return new Promise<never>((_, reject) => options?.signal?.addEventListener("abort", () => reject(new EngineError("cancelled", "cancelled"))));
  }
}

async function setup(client: FixtureClient = new FixtureClient()) {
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
  it("sits in the top bar after the save state and the switch to Review, never at the bottom", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    const el = status();
    expect(el).toHaveTextContent("Deleted street.mov");
    const header = el.closest("header")!;
    expect(header).not.toBeNull();
    const kids = Array.from(header.children);
    const save = kids.findIndex((k) => /Not saved to disk|Saved/.test(k.textContent ?? ""));
    // The bar's empty stretch, with the switch in it, comes first: a message takes from that, and nothing on either side moves.
    expect(kids[save + 1]!.getAttribute("data-tauri-drag-region")).not.toBeNull();
    expect(kids[save + 1]).toContainElement(screen.getByRole("button", { name: /^Review/ }));
    expect(kids.indexOf(el)).toBe(save + 2);
    // Nothing is shown over the timeline any more.
    expect(screen.getByRole("region", { name: "Timeline" }).parentElement!.querySelectorAll(":scope > [role=status]")).toHaveLength(0);
  });

  it("says how an export goes only while its card is closed", async () => {
    const { store } = await setup();
    const running = { id: 90, text: "Later edits won’t be included.", undoable: false, startedAt: Date.now(), cancellable: true, from: "p-walkthrough" };
    act(() => store.setState({ toast: running, exportOpen: true }));
    expect(screen.queryByTestId("action-status")).toBeNull();
    // Anything else is still said beside it.
    act(() => store.getState().notify("Can't split there."));
    expect(status()).toHaveTextContent("Can't split there.");
    act(() => store.setState({ toast: running, exportOpen: false }));
    expect(status()).toHaveTextContent("Later edits won’t be included.");
  });

  it("the Export button says how far the video is, never 100", async () => {
    const { store } = await setup();
    act(() => store.setState({ exporting: true }));
    const button = screen.getByRole("button", { name: /^Exporting/ });
    expect(button).toHaveTextContent("Exporting 0%");
    act(() => store.setState({ exportProgress: { stage: "drawing frames", percent: 42.7 } }));
    expect(button).toHaveTextContent("Exporting 42%");
    act(() => store.setState({ exportProgress: { stage: "drawing frames", percent: 100 } }));
    expect(button).toHaveTextContent("Exporting 99%");
  });

  it("offers Undo for an edit", async () => {
    const { store } = await setup();
    const user = userEvent.setup({ delay: null });
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    await user.click(within(status()).getByRole("button", { name: "Undo" }));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(true);
  });

  it("leaves a project's status and its Undo behind: never shown in, or undoing, the next project", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(within(status()).getByRole("button", { name: "Undo" })).toBeInTheDocument();
    act(() => store.getState().goHome());
    expect(store.getState().toast).toBeNull();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov")); // back in A
    await act(() => store.getState().openProject("p-walkthrough"));
    expect(store.getState().toast).toBeNull();
  });

  it("offers a status's Undo only in the project it came from", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(within(status()).getByRole("button", { name: "Undo" })).toBeInTheDocument();
    // A status that outlived a switch (it can't now; this is the guard behind it): no Undo on another project.
    act(() => store.setState((s) => ({ toast: { ...s.toast!, projectId: "p-launch" } })));
    expect(within(status()).queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("names the video's own project with another open, on the button too, and leaves its failure up for longer", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let fail = (_: Error) => {};
    const client = new BackgroundClient();
    client.exportVideo = () => new Promise<never>((_, no) => (fail = no));
    const { store } = await setup(client);
    act(() => void store.getState().exportVideo());
    const button = () => screen.getByRole("button", { name: /^Exporting \d+%$/ });
    expect(button()).toHaveAttribute("title", "Exporting First walkthrough as it was when you pressed Export. Later edits won’t be included.");
    await act(() => store.getState().openProject("p-launch"));
    expect(button()).toHaveAttribute("title", "Exporting First walkthrough.");
    vi.useFakeTimers();
    try {
      await act(async () => fail(new Error("The disk is full.")));
      act(() => vi.advanceTimersByTime(2 * STATUS_MS));
      expect(status()).toHaveTextContent("First walkthrough: Couldn’t export. The disk is full.");
      act(() => vi.advanceTimersByTime(STATUS_MS));
      act(() => vi.advanceTimersByTime(FADE_MS + 100));
      expect(store.getState().toast).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows the export's stage and percent as the engine reports them, and nothing once it ends", async () => {
    const client = new BackgroundClient();
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let run!: Promise<unknown>;
    act(() => void (run = store.getState().exportVideo()));
    expect(screen.queryByTestId("export-progress")).toBeNull();
    act(() => client.progress!({ percent: 42, stage: "drawing frames" }));
    expect(screen.getByTestId("export-progress")).toHaveTextContent("Drawing frames · 42%");
    // Its value, for screen readers to ask for, sits outside the live region.
    const bar = screen.getByRole("progressbar", { name: "Export" });
    expect(bar).toHaveAttribute("aria-valuenow", "42");
    expect(bar.closest('[aria-live]')).toBeNull();
    // An edit's status covers the export's: the percent and Cancel export stay.
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(within(status()).getByTestId("export-progress")).toHaveTextContent("Drawing frames · 42%");
    expect(within(status()).getByRole("button", { name: "Cancel export" })).toBeInTheDocument();
    fireEvent.click(within(status()).getByRole("button", { name: "Cancel export" }));
    await act(() => run);
    expect(store.getState().exportProgress).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(screen.queryByTestId("export-progress")).toBeNull();
  });

  it("keeps an export's status on one line, only its stage giving way, and an edit's free to wrap (L17)", async () => {
    const client = new BackgroundClient();
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    act(() => void store.getState().exportVideo());
    act(() => client.progress!({ percent: 42, stage: "drawing frames" }));
    const text = within(status()).getByText("Later edits won’t be included.");
    expect(text).toHaveAttribute("data-working");
    const progress = screen.getByTestId("export-progress");
    expect(progress.querySelector(".stage")).toHaveTextContent("Drawing frames ·");
    expect(progress.querySelector(".percent")).toHaveTextContent("42%");
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(within(status()).getByText("Deleted street.mov")).not.toHaveAttribute("data-working");
    act(() => store.getState().cancelExport());
  });

  it("keeps the export's Cancel at the end while an edit's status covers it (L15)", async () => {
    const { store } = await setup(new BackgroundClient());
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let run!: Promise<unknown>;
    act(() => void (run = store.getState().exportVideo()));
    expect(within(status()).getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
    expect(within(status()).getByText("Deleted street.mov")).toBeInTheDocument();
    const buttons = within(status()).getAllByRole("button").map((b) => b.textContent);
    expect(buttons).toEqual(["Undo", "Cancel export"]);
    fireEvent.click(within(status()).getByRole("button", { name: "Cancel export" }));
    await act(() => run);
    expect(store.getState().exporting).toBe(false);
    expect(within(status()).queryByRole("button", { name: "Cancel export" })).toBeNull();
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
    expect(status()).toHaveTextContent("DocsydeRelaunch.mp4 can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
    expect(status()).not.toHaveTextContent(/revision|ops\[/);
    expect(within(status()).queryByRole("button", { name: "Undo" })).toBeNull();
    const details = within(status()).getByRole("button", { name: "Details" });
    expect(details).toHaveAttribute("aria-expanded", "false");
    await user.click(details);
    expect(details).toHaveAttribute("aria-expanded", "true");
    const dialog = screen.getByRole("dialog", { name: "Details from the engine" });
    // The whole plain sentence, then the engine's own words.
    expect(dialog).toHaveTextContent("DocsydeRelaunch.mp4 can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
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

  describe("an editable copy with the Export dialog closed (20 review)", () => {
    /** A copy that runs until it's cancelled or `fail`ed. */
    class CopyClient extends BackgroundClient {
      copy: ((p: ExportProgress) => void) | undefined;
      fail!: (e: Error) => void;
      override exportProject: FixtureClient["exportProject"] = (_id, _folder, options) => {
        this.copy = options?.onProgress;
        return new Promise<never>((_, reject) => {
          this.fail = reject;
          options?.signal?.addEventListener("abort", () => reject(new EngineError("cancelled", "cancelled")));
        });
      };
    }
    const start = async () => {
      vi.spyOn(console, "warn").mockImplementation(() => {});
      const client = new CopyClient();
      const { store } = await setup(client);
      let run!: Promise<void>;
      act(() => void (run = store.getState().copyProject("Hand off")));
      return { client, store, ended: () => act(() => run) };
    };
    const lacks = (...originals: { assetId: string; changed: boolean }[]) => Object.assign(new EngineError("not_found", "…"), { originals });

    it("shows it running, on the Export button too, and cancels it from the status bar", async () => {
      const { client, store, ended } = await start();
      expect(status()).toHaveTextContent("Copying First walkthrough. Later edits won’t be included.");
      expect(screen.getByRole("button", { name: "Exporting…" })).toHaveAttribute("title", "Making an editable copy. Later edits won’t be included.");
      act(() => client.copy!({ percent: 41, stage: "copying media" }));
      expect(screen.getByTestId("export-progress")).toHaveTextContent("Copying media · 41%");
      expect(screen.getByRole("progressbar", { name: "Editable copy" })).toHaveAttribute("aria-valuenow", "41");
      // An edit's status covers it: Cancel copy stays, and its own status comes back after.
      await act(() => store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov"));
      expect(within(status()).getByRole("button", { name: "Cancel copy" })).toBeInTheDocument();
      act(() => store.getState().dismissToast());
      expect(status()).toHaveTextContent("Copying First walkthrough.");
      fireEvent.click(within(status()).getByRole("button", { name: "Cancel" }));
      await ended();
      expect(store.getState().projectCopy).toBeNull();
      expect(status()).toHaveTextContent("Copy cancelled. Nothing was saved.");
      expect(screen.getByRole("button", { name: "Export" })).toBeInTheDocument();
    });

    it("can be cancelled from another project, where it still shows", async () => {
      const { store, ended } = await start();
      // Home shows it too: homeWork.test.tsx.
      await act(() => store.getState().openProject("p-launch"));
      expect(store.getState().project!.id).toBe("p-launch");
      expect(status()).toHaveTextContent("Copying First walkthrough.");
      fireEvent.click(within(status()).getByRole("button", { name: "Cancel" }));
      await ended();
      expect(store.getState().projectCopy).toBeNull();
      expect(status()).toHaveTextContent("Copy cancelled. Nothing was saved.");
    });

    it("runs one at a time with a video export, and says why", async () => {
      const { client, store, ended } = await start();
      await act(async () => void (await store.getState().exportVideo()));
      expect(store.getState().exporting).toBe(false);
      expect(store.getState().toast?.text).toBe("Wait until the editable copy is done, or cancel it.");
      act(() => client.fail(new Error("Stop.")));
      await ended();
    });

    const PRODUCT = { assetId: "m-product", changed: false };
    const STREET = { assetId: "m-street", changed: true };
    it.each([
      ["missing", [PRODUCT, STREET], "Couldn’t make the editable copy. Original media is missing. Open Export to find it.", "Couldn’t make the editable copy of First walkthrough. Original media is missing: product.mp4."],
      ["changed", [STREET], "Couldn’t make the editable copy. Original media has changed since it was imported. Open Export to see which.", "Couldn’t make the editable copy of First walkthrough. Original media has changed since it was imported: street.mov."],
      ["refused otherwise", null, "Couldn’t make the editable copy. There isn’t enough free space on the disk.", "Couldn’t make the editable copy of First walkthrough. There isn’t enough free space on the disk."],
    ] as const)("says why it failed, for this project and from another: %s", async (_, originals, here, elsewhere) => {
      const error = () => (originals ? lacks(...originals) : new EngineError("no_space", "full"));
      const one = await start();
      act(() => one.client.fail(error()));
      await one.ended();
      expect(status()).toHaveTextContent(here);
      let run!: Promise<void>;
      act(() => {
        one.store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => ({ ...m, status: "ready" as const })) } }));
        void (run = one.store.getState().copyProject("Hand off"));
      });
      await act(() => one.store.getState().openProject("p-launch"));
      act(() => one.client.fail(error()));
      await act(() => run);
      expect(status()).toHaveTextContent(elsewhere);
    });
  });

  it("brings back from its button only what leaves the edit in the film; the menu asks for all", async () => {
    const client = Object.assign(new FixtureClient(), { bringBack: vi.fn(async () => null) });
    const apply = client.applyEdit.bind(client);
    client.applyEdit = async (...a) => ({ ...(await apply(...a)), endedRedo: true });
    const { store } = await setup(client);
    await act(async () => void (await store.getState().edit({ type: "delete", clipIds: ["c-beach"] }, "Deleted beach.mov")));
    await act(async () => void fireEvent.click(within(status()).getByRole("button", { name: "Bring back what you undid" })));
    expect(client.bringBack.mock.lastCall).toEqual(["p-walkthrough", true]);
    await act(async () => void (await store.getState().bringBack()));
    expect(client.bringBack.mock.lastCall).toEqual(["p-walkthrough", undefined]);
  });
});
