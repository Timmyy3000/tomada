import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Capability, TomadaClient } from "../../../adapter/client";
import { EngineError } from "../../../adapter/engine/mcp";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { captionTrack } from "../../../domain/captions";
import { createEditorStore, StoreContext } from "../../../state/store";
import { versionId } from "../../../domain/versions";
import { ExportHost, firstPoster } from "../ExportDialog";
import { formatBytes, presetOf, presets, timeLeft } from "../exportMath";

vi.setConfig({ testTimeout: 20_000 });
/** A job runs on a timer: on a busy PC it takes more than the second a find waits by itself. */
const SLOW = { timeout: 5000 };

/** The engine's refusals, on the demo client: settings can't change there yet. */
class EngineLike extends FixtureClient {
  override unsupported(cap: Capability) {
    if (cap === "exportSettings") return "The engine exports at the project’s own size, frame rate and format for now.";
    return super.unsupported(cap);
  }
}

async function setup(client: FixtureClient = new FixtureClient({ exportTick: 30 })) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <ExportHost />
    </StoreContext.Provider>,
  );
  act(() => store.getState().openExport());
  return { store, user: userEvent.setup({ delay: null }) };
}
const dialog = () => screen.getByRole("dialog", { name: "Export" });
const pick = async (user: ReturnType<typeof userEvent.setup>, field: string, option: string) => {
  await user.click(screen.getByRole("button", { name: new RegExp(`^${field}`) }));
  await user.click(screen.getByRole("option", { name: option }));
};

describe("Export: a video (20)", () => {
  it("opens on Video with the project's name, folder, preset and an estimate", async () => {
    await setup();
    expect(screen.getByRole("tab", { name: "Video" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("complementary", { name: "What is exported" })).toHaveTextContent("First walkthroughWhole timeline, 0:32");
    expect(screen.getByLabelText("Name")).toHaveValue("First walkthrough");
    expect(dialog()).toHaveTextContent(".mp4");
    expect(screen.getByLabelText("Name")).toHaveFocus();
    expect(dialog()).toHaveTextContent("Tomada > exports");
    expect(screen.getByRole("radio", { name: "Match project" })).toBeChecked();
    // Each preset says its size: 10 Mbps for 32 s, then 8 and 4.
    for (const size of ["40 MB", "32 MB", "16 MB"]) expect(dialog()).toHaveTextContent(size);
  });

  it("says the whole place aloud and on hovering, for a video and for a copy, and nothing where it isn't known", async () => {
    let folders: ReturnType<NonNullable<TomadaClient["exportFolders"]>> = { video: ["Documents", "Tomada", "exports"], project: ["Documents", "Tomada", "exports"], path: "C:\\Users\\Anna\\Documents\\Tomada\\exports" };
    class Placed extends FixtureClient {
      override exportFolders = () => folders as { video: string[]; project: string[] };
    }
    const { user, store } = await setup(new Placed());
    const place = (path: string) => screen.getByTitle(path);
    const video = place("C:\\Users\\Anna\\Documents\\Tomada\\exports");
    expect(video.querySelector("[aria-hidden]:not(svg)")).toHaveTextContent("Documents > Tomada > exports");
    expect(video.querySelector(".visually-hidden")).toHaveTextContent("C:\\Users\\Anna\\Documents\\Tomada\\exports");
    await user.click(screen.getByRole("tab", { name: "Editable project" }));
    const copy = place("C:\\Users\\Anna\\Documents\\Tomada\\exports\\First walkthrough");
    expect(copy.querySelector("[aria-hidden]:not(svg)")).toHaveTextContent("Documents > Tomada > exports > First walkthrough");

    folders = { video: [], project: [] };
    act(() => store.getState().closeExport());
    act(() => store.getState().openExport());
    expect(dialog()).not.toHaveTextContent("Save to");
    await user.click(screen.getByRole("tab", { name: "Editable project" }));
    expect(dialog()).not.toHaveTextContent("Save to");
  });

  it("exports in the quality chosen, Standard unless it is changed, and says the size of each", async () => {
    const { store, user } = await setup(new EngineLike({ exportTick: 30 }));
    const asked = vi.spyOn(FixtureClient.prototype, "exportVideo");
    expect(screen.getByRole("button", { name: "Quality: Standard" })).toBeEnabled();
    expect(dialog()).toHaveTextContent("40 MB");
    await pick(user, "Quality", "Draft, small file");
    expect(dialog()).toHaveTextContent("16 MB");
    await pick(user, "Quality", "High, for uploading");
    expect(dialog()).toHaveTextContent("64 MB");
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(asked.mock.lastCall![1]).toMatchObject({ quality: "high" });
    await waitFor(() => expect(store.getState().exporting).toBe(false), SLOW);
    // Nothing is remembered: the next one is Standard again.
    act(() => store.getState().openExport());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(asked.mock.lastCall![1]).toMatchObject({ quality: "standard" });
    await waitFor(() => expect(store.getState().exporting).toBe(false), SLOW);
    asked.mockRestore();
  });

  it("offers a fast export only where the graphics card can, off until it is switched on, in Standard quality only", async () => {
    class Card extends EngineLike {
      asked: unknown[] = [];
      byCard = true;
      canExportFast = async () => true;
      override async exportVideo(...args: Parameters<FixtureClient["exportVideo"]>) {
        this.asked.push(args[1]);
        return { ...(await super.exportVideo(...args)), fast: this.byCard };
      }
    }
    const client = new Card({ exportTick: 5 });
    const { store, user } = await setup(client);
    const fast = await screen.findByRole("switch", { name: "Fast export" });
    expect(fast).not.toBeChecked();
    expect(dialog()).toHaveTextContent("Your graphics card makes the file. Quicker for footage, hardly for 3D.");
    await user.click(fast);
    await pick(user, "Quality", "High, for uploading");
    expect(fast).toBeDisabled();
    expect(fast).not.toBeChecked();
    expect(dialog()).toHaveTextContent("Only in Standard quality.");
    await pick(user, "Quality", "Standard");
    expect(fast).toBeChecked();
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(client.asked[0]).toMatchObject({ quality: "standard", fast: true });
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    expect(dialog()).not.toHaveTextContent("the usual way");

    // The next one is as always, and one that the card gave up on says so.
    client.byCard = false;
    act(() => store.getState().openExport());
    expect(await screen.findByRole("switch", { name: "Fast export" })).not.toBeChecked();
    await user.click(screen.getByRole("switch", { name: "Fast export" }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    expect(dialog()).toHaveTextContent("Your graphics card couldn’t make it, so it was exported the usual way.");
    act(() => store.getState().openExport());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(client.asked[2]).not.toHaveProperty("fast");
    await waitFor(() => expect(store.getState().exporting).toBe(false), SLOW);
  });

  it("says nothing of a fast export where the graphics card can't, or the engine doesn't know", async () => {
    class NoCard extends FixtureClient {
      canExportFast = vi.fn(async () => false);
    }
    const client = new NoCard();
    await setup(client);
    await waitFor(() => expect(client.canExportFast).toHaveBeenCalledWith("p-walkthrough"));
    await act(async () => {});
    expect(screen.queryByRole("switch", { name: "Fast export" })).toBeNull();
    expect(dialog()).not.toHaveTextContent("Fast export");
  });

  it("marks a manual change Custom, and a preset puts its settings back", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: /Settings/ }));
    expect(screen.getByRole("heading", { name: "Settings" })).toBeInTheDocument();
    await pick(user, "Bitrate", "20 Mbps");
    expect(dialog()).toHaveTextContent("About 80 MB");
    await user.click(screen.getByRole("button", { name: "Back to export" }));
    expect(screen.getByRole("radio", { name: "Custom" })).toBeChecked();
    await user.click(screen.getByRole("radio", { name: "720p, smaller file" }));
    expect(screen.queryByRole("radio", { name: "Custom" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /Settings/ }));
    expect(screen.getByRole("button", { name: /^Resolution/ })).toHaveTextContent("1280 × 720");
    await user.keyboard("{Escape}");
    expect(screen.getByLabelText("Name")).toBeInTheDocument();
  });

  it("exports from the edit as it was, keeps running after Keep editing, and shows it done on reopening", async () => {
    const { store, user } = await setup();
    await user.clear(screen.getByLabelText("Name"));
    await user.type(screen.getByLabelText("Name"), "Cut one");
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(await screen.findByRole("heading", { name: "Exporting" })).toBeInTheDocument();
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    expect(dialog()).toHaveTextContent("Edits made now aren’t included.");
    await waitFor(() => expect(screen.getByRole("progressbar", { name: "Exporting video" })).toHaveAttribute("aria-valuenow", "30"));
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().exporting).toBe(true);
    await waitFor(() => expect(store.getState().exporting).toBe(false));
    act(() => store.getState().openExport());
    expect(screen.getByRole("heading", { name: "Exported" })).toBeInTheDocument();
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    expect(screen.getByRole("button", { name: "Play video" })).toHaveAttribute("title", "Demo mode writes no file.");
    expect(screen.getByRole("button", { name: "Play video" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Done" }));
    // A new open starts from the form again.
    act(() => store.getState().openExport());
    expect(screen.getByRole("button", { name: "Export video" })).toBeInTheDocument();
  });

  it("keeps counting time left from the first progress after Keep editing and reopening (20 review)", async () => {
    const { store, user } = await setup(new FixtureClient({ exportTick: 400 }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await waitFor(() => expect(store.getState().exportStartedAt).not.toBeNull());
    const started = store.getState().exportStartedAt;
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    // A minute has passed since the export started; reopening must not restart the clock.
    act(() => store.setState({ exportStartedAt: started! - 60_000 }));
    act(() => store.getState().openExport());
    expect(dialog()).toHaveTextContent(/About \d+ minutes? left/);
    await user.click(screen.getByRole("button", { name: "Cancel export" }));
    await waitFor(() => expect(store.getState().exportStartedAt).toBeNull());
  });

  it("cancels an export from the card: the card goes at once, and nothing comes up when the cancel lands", async () => {
    const { store, user } = await setup(new FixtureClient({ exportTick: 200 }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await user.click(await screen.findByRole("button", { name: "Cancel export" }));
    await waitFor(() => expect(store.getState().exporting).toBe(false));
    expect(store.getState().lastExport).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().toast?.text).toBe("Export cancelled. Nothing was saved.");
  });

  it("shows why an export failed, on the form, ready to try again", async () => {
    class Failing extends FixtureClient {
      override async exportVideo(): Promise<never> {
        throw new Error("The disk is full.");
      }
    }
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { user } = await setup(new Failing());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("The disk is full.");
    expect(screen.getByRole("button", { name: "Try again" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "Change settings" }));
    expect(screen.getByRole("heading", { name: "Settings" })).toBeInTheDocument();
  });

  it("stops on a missing original, names it and where it's used, until it is found", async () => {
    const { store, user } = await setup();
    const set = (status: "missing" | "ready") =>
      act(() => store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => (m.id === "m-product" ? { ...m, status } : m)) } })));
    set("missing");
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Original media missing");
    expect(dialog()).toHaveTextContent(store.getState().project!.media.find((m) => m.id === "m-product")!.name);
    expect(dialog()).toHaveTextContent(/Used at 0:12 – 0:20/);
    expect(store.getState().exporting).toBe(false);
    expect(screen.getByRole("button", { name: "Locate original" })).toHaveAttribute("title", "Locating media needs the Tomada desktop app.");
    set("ready");
    expect(screen.getByRole("button", { name: "Export video" })).toBeInTheDocument();
  });

  it("can't change settings where the engine exports at the project's own, and says so", async () => {
    const { user } = await setup(new EngineLike({ exportTick: 30 }));
    expect(dialog()).toHaveTextContent("The engine exports at the project’s own size, frame rate and format for now.");
    expect(screen.getAllByRole("radio").map((o) => o.getAttribute("aria-label"))).toEqual(["Match project"]);
    expect(dialog()).toHaveTextContent("40 MB");
    expect(dialog()).toHaveTextContent("The engine exports at the project’s own size, frame rate and format for now.");
    await user.click(screen.getByRole("button", { name: /Settings/ }));
    expect(screen.getByRole("button", { name: /^Bitrate/ })).toBeDisabled();
  });

  it("closes with Escape and keeps keys from the editor", async () => {
    const { store, user } = await setup();
    const spy = vi.fn();
    window.addEventListener("keydown", spy);
    await user.keyboard("{Escape}");
    expect(store.getState().exportOpen).toBe(false);
    expect(spy).not.toHaveBeenCalled();
    window.removeEventListener("keydown", spy);
  });
});

describe("Export: the card", () => {
  class Failing extends FixtureClient {
    override async exportVideo(): Promise<never> {
      throw new Error("The disk is full.");
    }
  }
  /** Someone at work elsewhere in the editor. */
  const elsewhere = () => document.body.appendChild(document.createElement("button"));

  it("Export pressed on a failed card opens the form, and the card can be closed", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { store, user } = await setup(new Failing());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await screen.findByRole("alert");
    act(() => store.getState().openExport());
    expect(screen.getByLabelText("Name")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await user.click(await screen.findByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().exportOpen).toBe(false);
  });

  it("Export pressed on a finished card puts the result away and opens the form", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Export video" }));
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    act(() => store.getState().openExport());
    expect(screen.getByRole("button", { name: "Export video" })).toBeInTheDocument();
    expect(store.getState().lastExport).toBeNull();
  });

  it("a card that ends by itself takes the focus only if it had it", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(screen.getByRole("button", { name: "Keep editing" })).toHaveFocus();
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    expect(screen.getByRole("button", { name: "Done" })).toHaveFocus();

    act(() => store.getState().openExport());
    await user.click(screen.getByRole("button", { name: "Export video" }));
    // At work on the timeline, whose keys come from the page itself: Space must not press anything in the card.
    act(() => (document.activeElement as HTMLElement).blur());
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    expect(document.body).toHaveFocus();
  });

  it("a job cancelled from the status bar takes its card along", async () => {
    const { store, user } = await setup(new FixtureClient({ exportTick: 200 }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    act(() => store.getState().cancelExport());
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  /** An export of the walkthrough as "Cut one" that goes on until it is told how it ends, and another project on screen. */
  async function leftBehind(to?: string) {
    let fail = (_: Error) => {};
    class Held extends FixtureClient {
      override exportVideo = () => new Promise<never>((_, no) => (fail = no));
    }
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { store, user } = await setup(new Held());
    // It begins with another picture than the demo's other films.
    act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, clips: s.project!.sequence.clips.filter((c) => c.assetId === "m-product") } } })));
    await user.clear(screen.getByLabelText("Name"));
    await user.type(screen.getByLabelText("Name"), "Cut one");
    await user.click(screen.getByRole("radio", { name: "720p, smaller file" }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    const own = store.getState().project!;
    const other = store.getState().recents.find((p) => p.id !== own.id)?.id ?? "p-launch";
    await act(() => store.getState().openProject(other));
    if (to === own.id) await act(() => store.getState().openProject(own.id));
    // The demo has no versions: another one of the same film, as far as the card goes.
    else if (to) act(() => store.setState({ project: { ...own, id: to } }));
    act(() => store.getState().openExport());
    return { store, user, own, fail: (why: string) => act(async () => fail(new Error(why))) };
  }

  it("a running export keeps its own name and picture with another project open, and says whose it is", async () => {
    const { store, own, fail } = await leftBehind();
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    expect(dialog()).not.toHaveTextContent(store.getState().project!.name);
    expect(dialog()).toHaveTextContent(`From your project “${own.name}”.`);
    // Its picture too: that of its first clip.
    expect(store.getState().exportJob!.project).toBe(own);
    expect(firstPoster(own)).not.toBe(firstPoster(store.getState().project!));
    expect(dialog().querySelector("img")?.getAttribute("src")).toBe(firstPoster(own));
    // Failed, it is no word about the project on screen: the status line says whose it was.
    await fail("The disk is full.");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().toast?.text).toBe(`${own.name}: Couldn’t export. The disk is full.`);
    act(() => store.getState().openExport());
    expect(screen.getByLabelText("Name")).toHaveValue(store.getState().project!.name);
  });

  it("back on its own project it is the same export still, and is tried again as it was asked for", async () => {
    const { store, user, fail } = await leftBehind("p-walkthrough");
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    expect(dialog()).not.toHaveTextContent("From your project");
    await fail("The disk is full.");
    expect(screen.getByRole("alert")).toHaveTextContent("The disk is full.");
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    const again = vi.spyOn(store.getState().client, "exportVideo" as never);
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(again).toHaveBeenCalledWith("p-walkthrough", expect.objectContaining({ name: "Cut one.mp4", quality: "standard", settings: expect.objectContaining({ width: 1280, height: 720 }) }));
  });

  it("says so when it is another version of the same project", async () => {
    await leftBehind(versionId("p-walkthrough", "short"));
    expect(dialog()).toHaveTextContent("Cut one.mp4");
    expect(dialog()).toHaveTextContent("From another version of this project.");
  });

  it("another project's export that is done isn't shown as failed", async () => {
    const { store, user } = await setup(new FixtureClient({ exportTick: 100 }));
    await user.click(screen.getByRole("button", { name: "Export video" }));
    const other = store.getState().recents.find((p) => p.id !== "p-walkthrough")?.id ?? "p-launch";
    await act(() => store.getState().openProject(other));
    expect(store.getState().project?.id).toBe(other);
    act(() => store.getState().openExport());
    expect(store.getState().exporting).toBe(true);
    await waitFor(() => expect(store.getState().exporting).toBe(false), SLOW);
    expect(screen.queryByText(/Couldn’t export/)).toBeNull();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(store.getState().toast?.outcome).toBe("ok");
  });

  it("an export that ends leaves the focus in another open dialog", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Export video" }));
    const other = document.body.appendChild(document.createElement("div"));
    other.setAttribute("role", "dialog");
    other.setAttribute("aria-modal", "true");
    const field = other.appendChild(document.createElement("input"));
    act(() => field.focus());
    await screen.findByRole("heading", { name: "Exported" }, SLOW);
    expect(field).toHaveFocus();
    other.remove();
  });

  it("Escape in the settings goes back to the form from the head and the foot too, keeping the name", async () => {
    const { user } = await setup();
    await user.type(screen.getByLabelText("Name"), " two");
    for (const from of ["Close", "Export video"]) {
      await user.click(screen.getByRole("button", { name: "Settings" }));
      act(() => screen.getByRole("button", { name: from }).focus());
      await user.keyboard("{Escape}");
      expect(screen.getByLabelText("Name")).toHaveValue("First walkthrough two");
    }
  });

  it("a copy refused while the focus is elsewhere stays a card until asked for", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    class Slow extends FixtureClient {
      override exportProject = () => new Promise<never>((_, reject) => setTimeout(() => reject(new EngineError("unsafe_path", '"exports/x" already exists')), 60));
    }
    const { user } = await setup(new Slow());
    await user.click(screen.getByRole("tab", { name: "Editable project" }));
    await user.click(screen.getByRole("button", { name: "Create copy" }));
    const other = elsewhere();
    act(() => other.focus());
    await screen.findByRole("heading", { name: "Couldn’t make the copy" }, SLOW);
    expect(screen.getByRole("dialog", { name: "Export" })).not.toHaveAttribute("aria-modal");
    expect(other).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByLabelText("Folder name")).toBeInTheDocument();
    other.remove();
  });
});

describe("Export: an editable project (20)", () => {
  it("copies every version and the originals into a named folder, without chats or credentials", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("tab", { name: "Editable project" }));
    expect(screen.getByLabelText("Folder name")).toHaveValue("First walkthrough");
    expect(dialog()).toHaveTextContent("Documents > Tomada > First walkthrough");
    expect(dialog()).toHaveTextContent(/Goes with itEvery version, the whole history and the \d+ original media files/);
    expect(dialog()).toHaveTextContent("Stays hereChats, sign-ins and review notes");
    expect(await within(dialog()).findByText(/About \d/)).toBeInTheDocument();
    await user.clear(screen.getByLabelText("Folder name"));
    expect(screen.getByRole("button", { name: "Create copy" })).toBeDisabled();
    await user.type(screen.getByLabelText("Folder name"), "Hand off");
    await user.click(screen.getByRole("button", { name: "Create copy" }));
    expect(screen.getByRole("progressbar", { name: "Creating the editable copy" })).toBeInTheDocument();
    expect(await screen.findByRole("heading", { name: "Editable copy made" }, SLOW)).toBeInTheDocument();
    expect(screen.getByTitle("~/Documents/Tomada/Hand off")).toHaveTextContent(/^Hand off, \d/);
  });

  const openCopy = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(screen.getByRole("tab", { name: "Editable project" }));
    await user.click(screen.getByRole("button", { name: "Create copy" }));
  };

  it("goes on after Keep editing, says so when it's done, and shows it on reopening", async () => {
    const { store, user } = await setup();
    await openCopy(user);
    expect(dialog()).toHaveTextContent("Edits made now aren’t included.");
    expect(await screen.findByText("Copying media…")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().projectCopy?.status).toBe("running");
    await waitFor(() => expect(store.getState().projectCopy?.status).toBe("done"));
    expect(store.getState().toast?.text).toBe("Made an editable copy of First walkthrough: First walkthrough.");
    act(() => store.getState().openExport());
    expect(screen.getByRole("heading", { name: "Editable copy made" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Done" }));
    act(() => store.getState().openExport());
    expect(screen.getByRole("button", { name: "Export video" })).toBeInTheDocument();
  });

  it("cancels: nothing is saved and the card goes", async () => {
    const { store, user } = await setup(new FixtureClient({ exportTick: 200 }));
    await openCopy(user);
    await user.click(screen.getByRole("button", { name: "Cancel copy" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(store.getState().projectCopy).toBeNull());
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("says which files were left out", async () => {
    class LeavesOut extends FixtureClient {
      override exportProject = async () => ({ path: "D:/Work/exports/Cut", bytes: 5e6, leftOut: ["spare.mp4", "old.wav"] });
    }
    const { user } = await setup(new LeavesOut());
    await openCopy(user);
    expect(await screen.findByText("Left out, because the original is missing or changed and the project doesn’t use it now: spare.mp4, old.wav.")).toBeInTheDocument();
  });

  it("says when the copy can't be shown any more, until a try that works", async () => {
    const revealPath = vi.fn(async (_path: string) => {}).mockRejectedValueOnce("not found");
    class Reveals extends FixtureClient {
      override exportProject = async () => ({ path: "D:/Work/exports/Cut", bytes: 5e6 });
      revealPath = revealPath;
    }
    const { user } = await setup(new Reveals());
    await openCopy(user);
    await user.click(await screen.findByRole("button", { name: "Show in folder" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Windows couldn’t open it. It may have been moved or deleted.");
    await user.click(screen.getByRole("button", { name: "Show in folder" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(revealPath.mock.calls).toEqual([["D:/Work/exports/Cut"], ["D:/Work/exports/Cut"]]);
  });

  /** A client whose first copy is refused with `error`; later ones are made. */
  const refusing = (error: Error) =>
    new (class extends FixtureClient {
      tries = 0;
      override exportProject: FixtureClient["exportProject"] = async (id, name, options) => {
        if (!this.tries++) throw error;
        return FixtureClient.prototype.exportProject.call(this, id, name, options);
      };
    })({ exportTick: 5 });

  it("shows a refusal on the form in plain words, ready for another name", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { user } = await setup(refusing(new EngineError("unsafe_path", '"exports/First walkthrough" already exists; choose a new name')));
    await openCopy(user);
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn’t create the copy. There’s already something called First walkthrough there. Choose another folder name.");
    await user.click(screen.getByRole("button", { name: "Create copy" }));
    expect(await screen.findByRole("heading", { name: "Editable copy made" }, SLOW)).toBeInTheDocument();
  });

  const lacks = (changed: boolean, assetId = "m-product") => Object.assign(new EngineError("not_found", "…"), { originals: [{ assetId, changed }] });

  it("shows a missing original the engine named, without a preview-copy button, until it's found", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { store, user } = await setup(refusing(lacks(false)));
    await openCopy(user);
    expect(await screen.findByRole("alert")).toHaveTextContent("Original media missing");
    expect(dialog()).toHaveTextContent("Locate it to make the copy.");
    expect(dialog()).toHaveTextContent(/Used at 0:12 – 0:20/);
    expect(screen.queryByRole("button", { name: /preview copy/ })).toBeNull();
    // Media shows it missing too, which is what lets Locate work.
    expect(store.getState().project!.media.find((m) => m.id === "m-product")!.status).toBe("missing");
    act(() => store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => (m.id === "m-product" ? { ...m, status: "ready" as const } : m)) } })));
    expect(screen.getByRole("button", { name: "Create copy" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("asks for a changed original back, and tries again", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { user } = await setup(refusing(lacks(true)));
    await openCopy(user);
    expect(await screen.findByRole("alert")).toHaveTextContent("Original media changed");
    expect(dialog()).toHaveTextContent("The file has changed since it was imported, and a copy needs the original. Put the original back, then try again.");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("heading", { name: "Editable copy made" }, SLOW)).toBeInTheDocument();
  });

  it("opens on the missing original when the copy was refused while the dialog was closed", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    class Slow extends FixtureClient {
      override exportProject = () => new Promise<never>((_, reject) => setTimeout(() => reject(lacks(false)), 60));
    }
    const { store, user } = await setup(new Slow());
    await openCopy(user);
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(store.getState().toast?.text).toBe("Couldn’t make the editable copy. Original media is missing. Open Export to find it."));
    act(() => store.getState().openExport());
    expect(screen.getByRole("alert")).toHaveTextContent("Original media missing");
  });
});

describe("export arithmetic (20)", () => {
  it("estimates, names presets and counts time left from progress, never the clock alone", async () => {
    expect(formatBytes(48_750_000)).toBe("49 MB");
    expect(formatBytes(1_200_000_000)).toBe("1.2 GB");
    expect(timeLeft(61, 19_000)).toBe("About 13 seconds left");
    expect(timeLeft(2, 1000)).toBeNull();
    expect(timeLeft(10, 60_000)).toBe("About 9 minutes left");
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    expect(presetOf(p, presets(p)[1]!.settings)).toBe("web1080");
    expect(presetOf(p, { ...presets(p)[0]!.settings, captions: "burn" })).toBe("custom");
    fireEvent.keyDown(document.body, { key: "x" });
  });

  it("burns captions in by default when the viewer shows them, as the engine does (18)", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = () => store.getState().project!;
    expect(presets(p())[0]!.settings.captions).toBe("off");
    await store.getState().edit({ type: "setCaptions", captions: captionTrack([{ id: "q1", start: 0, end: 30, text: "Hi." }]) }, "x");
    expect(presets(p()).map((x) => x.settings.captions)).toEqual(["burn", "burn", "burn"]);
    await store.getState().edit({ type: "captionTrack", patch: { hidden: true } }, "x");
    expect(presets(p())[0]!.settings.captions).toBe("off");
  });
});
