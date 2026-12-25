import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { useItemDrag } from "../../../app/dnd/itemDrag";
import { cancelPointer, clearHover, fileDrag, moveTo, pressOn } from "../../../test/itemDrag";
import { createEditorStore, StoreContext } from "../../../state/store";
import { MEDIA_VIEW_KEY, MediaPanel, mediaLayout } from "../MediaPanel";
import { ToolRail } from "../ToolRail";
import { peaksCache, peaksKey } from "../peaks";
import { EngineError } from "../../../adapter/engine/mcp";

let store: ReturnType<typeof createEditorStore>;
let client: FixtureClient;

const mount = () =>
  render(
    <StoreContext.Provider value={store}>
      <ToolRail />
      <MediaPanel />
    </StoreContext.Provider>,
  );

beforeEach(async () => {
  client = new FixtureClient();
  store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  mount();
});

const options = () => screen.getAllByRole("option");
const row = (name: string) => screen.getByRole("option", { name: new RegExp(name.replace(".", "\\.")) });
/** Opens the search from its button. */
const openSearch = async (user: ReturnType<typeof userEvent.setup>) => (await user.click(screen.getByRole("button", { name: "Search media" })), screen.getByRole("searchbox", { name: "Search media" }));
/** Picks from the one menu for size, names, type, folder and sort. */
const choose = async (user: ReturnType<typeof userEvent.setup>, group: string, item: RegExp) => {
  if (!screen.queryByRole("dialog", { name: "View options" })) await user.click(screen.getByRole("button", { name: /^View options/ }));
  await user.click(within(screen.getByRole("group", { name: group })).getByRole("menuitemradio", { name: item }));
};
/** What the panel's foot says about a file, and the button it has for it. */
const foot = () => document.querySelector<HTMLElement>("[data-media-detail]");

describe("MediaPanel", () => {
  it("lists project media with durations", () => {
    expect(options()).toHaveLength(7);
    // The picture's duration badge is hidden from assistive tech; the name reads it once.
    expect(row("product.mp4")).toHaveAccessibleName(/^product\.mp4\s*0:08/);
    expect(row("interview-b.mp4")).toHaveAccessibleName(/^interview-b\.mp4\s*1:12/);
  });

  it("search filters by name and Escape clears", async () => {
    const user = userEvent.setup();
    expect(screen.queryByRole("searchbox")).toBeNull();
    const search = await openSearch(user);
    expect(search).toHaveFocus();
    await user.type(search, "beach");
    expect(options()).toHaveLength(1);
    expect(row("beach-01.mov")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear search" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(search).toHaveValue("");
    expect(options()).toHaveLength(7);
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();
    // Empty, it closes, and the focus is back on its button. Closing it with words in it drops them.
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("searchbox")).toBeNull();
    expect(screen.getByRole("button", { name: "Search media" })).toHaveFocus();
    await user.type(await openSearch(user), "drone");
    expect(screen.getByRole("heading", { name: "Nothing called drone" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close search" }));
    expect(options()).toHaveLength(7);
  });

  it("clicking a row previews it in the viewer as Source", async () => {
    const user = userEvent.setup();
    await user.click(row("harbor.mp4"));
    const s = store.getState();
    expect(s.playTarget).toBe("source");
    expect(s.source?.assetId).toBe("m-harbor");
    expect(row("harbor.mp4")).toHaveAttribute("aria-selected", "true");
  });

  it("arrow keys move selection and Enter adds at the playhead", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Show as list" }));
    await user.click(row("street.mov"));
    await user.keyboard("{ArrowUp}");
    expect(store.getState().selectedAssetId).toBe("m-interview");
    expect(row("interview-b.mp4")).toHaveFocus();
    expect(row("interview-b.mp4")).toHaveAttribute("tabindex", "0");
    const before = store.getState().project!.sequence.clips.length;
    await user.keyboard("{Enter}");
    const after = store.getState().project!.sequence.clips;
    expect(after.length).toBeGreaterThan(before);
    expect(after.filter((c) => store.getState().selectedClipIds.includes(c.id)).every((c) => c.assetId === "m-interview")).toBe(true);
  });

  it("marks media used on the timeline", () => {
    for (const name of ["street.mov", "interview-b.mp4", "product.mp4", "beach-01.mov", "product-still.jpg", "warm-loop.m4a"]) expect(within(row(name)).getByText("On timeline")).toBeInTheDocument();
    for (const name of ["harbor.mp4"]) expect(within(row(name)).queryByText("On timeline")).not.toBeInTheDocument();
  });

  it("highlights the asset of a clip selected on the timeline", () => {
    act(() => store.getState().selectClips(["c-product"]));
    expect(row("product.mp4")).toHaveAttribute("aria-selected", "true");
  });

  it("filters by folder and by type", async () => {
    const user = userEvent.setup();
    await choose(user, "Folder", /^Sound ?1$/);
    expect(options()).toHaveLength(1);
    expect(screen.getByRole("listbox")).toHaveAccessibleName("Sound");
    expect(screen.getByRole("button", { name: "View options, showing Sound" })).toBeInTheDocument();
    await choose(user, "Folder", /^All folders$/);
    await choose(user, "Type", /^Audio$/);
    expect(options().map((o) => o.getAttribute("data-asset-id"))).toEqual(["m-music"]);
    // Nothing of the kind in the folder: one press shows every file again.
    await choose(user, "Folder", /^Sound/);
    await choose(user, "Type", /^Images/);
    await user.click(screen.getByRole("button", { name: "Show all files" }));
    expect(options()).toHaveLength(7);
  });

  it("makes the grid's pictures larger or smaller, and shows their names always, remembered per user", async () => {
    const user = userEvent.setup();
    const columns = () => screen.getByRole("listbox").style.gridTemplateColumns;
    expect(columns()).toContain("repeat(3,");
    await user.click(screen.getByRole("button", { name: "View options" }));
    fireEvent.change(screen.getByRole("slider", { name: "Picture size" }), { target: { value: "2" } });
    expect(columns()).toContain("repeat(2,");
    fireEvent.change(screen.getByRole("slider", { name: "Picture size" }), { target: { value: "0" } });
    expect(columns()).toContain("repeat(4,");
    expect(screen.getByRole("listbox")).not.toHaveAttribute("data-names");
    await user.click(screen.getByRole("switch", { name: "Names in the grid" }));
    cleanup();
    mount();
    expect(columns()).toContain("repeat(4,");
    expect(screen.getByRole("listbox")).toHaveAttribute("data-names");
  });

  it("shows a grid by default; the list choice is remembered per user", async () => {
    const user = userEvent.setup();
    expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "grid");
    await user.click(row("street.mov"));
    await user.keyboard("{ArrowLeft}");
    expect(store.getState().selectedAssetId).toBe("m-interview");
    // Three columns before the panel is measured: Up moves a row.
    await user.keyboard("{ArrowUp}");
    expect(store.getState().selectedAssetId).toBe(options()[2]!.getAttribute("data-asset-id"));
    await user.click(screen.getByRole("button", { name: "Show as list" }));
    expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "list");
    expect(localStorage.getItem(MEDIA_VIEW_KEY)).toBe("list");
    await user.click(screen.getByRole("button", { name: "Show as grid" }));
    expect(localStorage.getItem(MEDIA_VIEW_KEY)).toBe("grid");
  });

  it("opens in the stored view, and in the grid when storage can't be read", () => {
    cleanup();
    localStorage.setItem(MEDIA_VIEW_KEY, "list");
    mount();
    expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "list");
    cleanup();
    const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    try {
      mount();
      expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "grid");
    } finally {
      read.mockRestore();
    }
  });

  it("in the grid, Up and Down stay put on the first and last row", async () => {
    const user = userEvent.setup();
    const ids = () => options().map((o) => o.getAttribute("data-asset-id")!);
    const at = () => store.getState().selectedAssetId;
    await user.click(options()[1]!); // first row, middle
    await user.keyboard("{ArrowUp}");
    expect(at()).toBe(ids()[1]);
    await user.click(options()[4]!); // 7 items in 3 columns: nothing below index 4
    await user.keyboard("{ArrowDown}");
    expect(at()).toBe(ids()[4]);
    await user.keyboard("{ArrowUp}");
    expect(at()).toBe(ids()[1]);
    await user.click(options()[6]!); // last row
    await user.keyboard("{ArrowDown}");
    expect(at()).toBe(ids()[6]);
  });

  it("an audio tile decodes its waveform only once on screen, behind the timeline's", () => {
    cleanup();
    peaksCache.reset();
    const seen: ((entries: { isIntersecting: boolean }[]) => void)[] = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(cb: (entries: { isIntersecting: boolean }[]) => void) {
          seen.push(cb);
        }
        observe() {}
        disconnect() {}
      },
    );
    // usePeaks asks through `use`, which calls the cache's own get.
    const ask = vi.spyOn(peaksCache, "use");
    try {
      mount();
      const audio = store.getState().project!.media.find((m) => m.kind === "audio")!;
      const key = peaksKey(audio)!;
      expect(key).toBeTruthy();
      expect(peaksCache.peek(key)).toBeUndefined();
      act(() => seen.forEach((cb) => cb([{ isIntersecting: true }])));
      expect(peaksCache.peek(key)).toBeDefined();
      // A tile asks at low priority, behind the timeline.
      expect(ask).toHaveBeenCalledWith(key, true);
      expect(ask).not.toHaveBeenCalledWith(key, false);
    } finally {
      ask.mockRestore();
      vi.unstubAllGlobals();
      peaksCache.reset();
    }
  });

  it("three columns from 456 px, two from 220 px, a list below that keeps the preferred view for when it widens", () => {
    expect(mediaLayout(488, "grid")).toMatchObject({ view: "grid", columns: 3, narrow: false });
    expect(mediaLayout(456, "grid")).toMatchObject({ view: "grid", columns: 3 });
    expect(mediaLayout(455, "grid")).toMatchObject({ view: "grid", columns: 2, narrow: true });
    expect(mediaLayout(220, "grid")).toMatchObject({ view: "grid", columns: 2 });
    expect(mediaLayout(219, "grid")).toMatchObject({ view: "list", columns: 1, forcedList: true });
    expect(mediaLayout(600, "list")).toMatchObject({ view: "list", columns: 1, forcedList: false });
    expect(mediaLayout(null, "grid")).toMatchObject({ view: "grid", columns: 3 });
  });

  it("narrower than it opens, keeps the grid and its switch in the view menu, and the panel's name whole", async () => {
    cleanup();
    const width = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(230);
    try {
      const user = userEvent.setup();
      mount();
      expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "grid");
      expect(screen.queryByRole("button", { name: "Show as list" })).toBeNull();
      await user.click(screen.getByRole("button", { name: "View options" }));
      await user.click(screen.getByRole("menuitem", { name: "Show as list" }));
      expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "list");
    } finally {
      width.mockRestore();
    }
  });

  it("keeps the search in sight when a narrow panel it was typed in gets wider", async () => {
    cleanup();
    const resized: (() => void)[] = [];
    vi.stubGlobal("ResizeObserver", class {
      constructor(cb: () => void) {
        resized.push(cb);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    });
    const width = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(230);
    try {
      const user = userEvent.setup();
      mount();
      await user.type(screen.getByRole("searchbox", { name: "Search media" }), "beach");
      width.mockReturnValue(300);
      act(() => resized.forEach((f) => f()));
      expect(screen.getByRole("searchbox", { name: "Search media" })).toHaveValue("beach");
      await user.click(screen.getByRole("button", { name: "Close search" }));
      expect(options()).toHaveLength(7);
    } finally {
      width.mockRestore();
      vi.unstubAllGlobals();
    }
  });

  it("marks a file whose sound can't play here on its picture, not only for a screen reader", () => {
    vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("probably");
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-harbor" ? { ...m, codecs: { video: "h264", audio: "dts" } } : m)) } });
    });
    const mark = within(row("harbor.mp4")).getByRole("img", { name: /^Sound can’t play here/ });
    expect(mark.closest(".visually-hidden")).toBeNull();
    vi.restoreAllMocks();
  });

  it("says how many files an empty folder has as it does for the others", async () => {
    const user = userEvent.setup();
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, folders: [...p.folders, { id: "f-none", name: "Unused" }] } });
    });
    await user.click(screen.getByRole("button", { name: "View options" }));
    const said = (name: RegExp) => screen.getByRole("menuitemradio", { name }).lastElementChild!;
    expect(said(/^Unused/)).toHaveTextContent(/^0$/);
    expect(said(/^Unused/).className).toBe(said(/^Sound/).className);
  });

  it("sorts by name, and the newest and the longest first", async () => {
    const user = userEvent.setup();
    const ids = store.getState().project!.media.map((m) => m.id);
    const shown = () => options().map((o) => o.getAttribute("data-asset-id"));
    expect(shown()).toEqual([...ids].reverse());
    await choose(user, "Sort", /^Name$/);
    expect(shown()[0]).toBe("m-beach");
    await choose(user, "Sort", /^Longest first$/);
    expect(shown()[0]).toBe("m-interview");
  });

  it("shows why a file was rejected and offers Retry", async () => {
    const user = userEvent.setup({ applyAccept: false });
    const input = screen.getByTestId("media-import-input") as HTMLInputElement;
    await user.upload(input, new File(["x"], "x.toma"));
    expect(await screen.findByText(/x\.toma/)).toBeInTheDocument();
    expect(screen.getByText(/Open one project or choose media files\./)).toBeInTheDocument();
    const click = vi.spyOn(input, "click");
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(click).toHaveBeenCalled();
  });

  it("imports files and shows progress", async () => {
    const user = userEvent.setup();
    let finish!: () => void;
    vi.spyOn(client, "importFiles").mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = () =>
            resolve({ imported: [{ id: "m-new", name: "new.mp4", kind: "video", duration: 90, hasAudio: true, status: "ready", addedAt: Date.now() + 1 }], rejected: [] });
        }),
    );
    await user.upload(screen.getByTestId("media-import-input"), [new File(["x"], "new.mp4", { type: "video/mp4" })]);
    expect(screen.getByText("Importing 1 file")).toBeInTheDocument();
    await act(async () => finish());
    expect(row("new.mp4")).toBeInTheDocument();
    expect(screen.getByText("Imported 1 file.")).toBeInTheDocument();
  });

  it("never shows a blank tile: a film frame with the duration while loading, then No preview if it can't be decoded", async () => {
    vi.useFakeTimers();
    try {
      const made: HTMLVideoElement[] = [];
      const real = document.createElement.bind(document);
      vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
        const el = real(tag);
        if (tag === "video") made.push(el as HTMLVideoElement);
        return el;
      });
      const p = store.getState().project!;
      const clip = { id: "m-own", name: "broll.mp4", kind: "video" as const, duration: 330, hasAudio: false, url: "blob:own", status: "ready" as const, addedAt: Date.now() + 5 };
      act(() => store.setState({ project: { ...p, media: [...p.media, clip] } }));
      const tile = () => row("broll.mp4").querySelector("[data-state]")!;
      expect(tile().getAttribute("data-state")).toBe("loading");
      // On a grid tile the duration sits on the picture as a clock.
      expect(tile().textContent).toBe("0:11");
      expect(tile().querySelector("svg")).not.toBeNull();
      await act(async () => vi.runOnlyPendingTimers());
      await act(async () => made.at(-1)!.onerror!(new Event("error")));
      expect(tile().getAttribute("data-state")).toBe("failed");
      expect(tile().textContent).toBe("No preview0:11");
    } finally {
      vi.useRealTimers();
    }
  });

  it("clears the import notice after 4 s or on the next action, but keeps rejections until dismissed", async () => {
    const asset = { id: "m-new", name: "new.mp4", kind: "video" as const, duration: 90, hasAudio: true, status: "ready" as const, addedAt: Date.now() + 1 };
    vi.spyOn(client, "importFiles").mockResolvedValue({ imported: [asset], rejected: [{ name: "x.toma", reason: "Open one project or choose media files." }] });
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      await user.upload(screen.getByTestId("media-import-input"), [new File(["x"], "new.mp4", { type: "video/mp4" })]);
      expect(await screen.findByText("Imported 1 file.")).toBeInTheDocument();
      await act(async () => {}); // the notice's effect starts its timer
      await act(async () => vi.advanceTimersByTime(4100));
      expect(screen.queryByText("Imported 1 file.")).not.toBeInTheDocument();
      expect(screen.getByText(/x\.toma/)).toBeInTheDocument();

      vi.mocked(client.importFiles).mockResolvedValue({ imported: [{ ...asset, id: "m-2", name: "two.mp4" }], rejected: [] });
      await user.upload(screen.getByTestId("media-import-input"), [new File(["x"], "two.mp4", { type: "video/mp4" })]);
      expect(await screen.findByText("Imported 1 file.")).toBeInTheDocument();
      // Let the notice's effect run, then arm its listeners.
      await act(async () => {});
      await act(async () => vi.advanceTimersByTime(10));
      fireEvent.pointerDown(row("product.mp4"));
      expect(screen.queryByText("Imported 1 file.")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("rows start a pointer drag of the asset once the pointer moves a few pixels", () => {
    pressOn(row("product.mp4"), 10, 10);
    moveTo(null, 12, 11);
    expect(useItemDrag.getState().item).toBeNull();
    moveTo(null, 40, 10);
    expect(useItemDrag.getState()).toMatchObject({ source: "pointer", item: { kind: "asset", assetId: "m-product", label: "product.mp4", meta: "8 s · no sound" } });
    cancelPointer();
    expect(useItemDrag.getState().item).toBeNull();
  });

  it("the click that ends a drag doesn't open the item in the viewer", async () => {
    pressOn(row("product.mp4"), 10, 10);
    moveTo(null, 60, 10);
    await act(async () => {
      fireEvent.pointerUp(window, { clientX: 60, clientY: 10, pointerId: 7 });
      fireEvent.click(row("product.mp4"));
    });
    expect(store.getState().playTarget).toBe("timeline");
    clearHover();
  });
});

describe("MediaPanel: files dropped from the OS (desktop app)", () => {
  const panel = () => document.querySelector<HTMLElement>('[data-drop-zone="media"]')!;
  afterEach(clearHover);

  it("highlights on enter, clears on leave, and imports the dropped paths through the client", async () => {
    const product = store.getState().project!.media.find((m) => m.id === "m-product")!;
    const importDroppedPaths = vi.fn(async (_p: string, paths: string[]) => ({
      imported: paths.filter((x) => x.endsWith(".mp4")).map((x, i) => ({ ...product, id: `m-drop-${i}`, name: x.split(/[\\/]/).pop()! })),
      rejected: paths.filter((x) => !x.endsWith(".mp4")).map((x) => ({ name: x.split(/[\\/]/).pop()!, reason: "Only media files can be imported." })),
    }));
    (client as unknown as { importDroppedPaths: typeof importDroppedPaths }).importDroppedPaths = importDroppedPaths;
    const paths = ["C:\\Users\\me\\Videos\\broll-1.mp4", "C:\\Users\\me\\Videos\\notes.txt"];

    await fileDrag({ type: "enter", paths, x: 50, y: 50 }, () => row("product.mp4"));
    expect(panel()).toHaveAttribute("data-dropping");
    expect(screen.getByText("Import 2 files")).toBeInTheDocument();
    await fileDrag({ type: "leave" });
    expect(panel()).not.toHaveAttribute("data-dropping");

    await fileDrag({ type: "enter", paths, x: 50, y: 50 }, () => row("product.mp4"));
    await fileDrag({ type: "over", x: 60, y: 60 });
    expect(await fileDrag({ type: "drop", paths, x: 60, y: 60 })).toBe(true);
    expect(importDroppedPaths).toHaveBeenCalledWith("p-walkthrough", paths);
    expect(panel()).not.toHaveAttribute("data-dropping");
    expect(await screen.findByText(/Imported 1 file/)).toBeInTheDocument();
    expect(screen.getByText(/wasn’t imported/)).toHaveTextContent("notes.txt wasn’t imported. Only media files can be imported.");
    expect(row("broll-1.mp4")).toBeInTheDocument();
  });

  it("without the desktop app, dropped paths are refused with a reason", async () => {
    await fileDrag({ type: "drop", paths: ["/tmp/a.mp4"], x: 5, y: 5 }, () => row("product.mp4"));
    expect(await screen.findByText(/wasn’t imported/)).toHaveTextContent("a.mp4 wasn’t imported. Dropped files can only be imported in the desktop app.");
  });
});

describe("ToolRail", () => {
  it("each tool of the library is a disclosure for its panel", async () => {
    const user = userEvent.setup();
    const media = screen.getByRole("button", { name: "Media" });
    expect(media).toHaveAttribute("aria-expanded", "true");
    expect(media).toHaveAttribute("aria-controls", "stack-left-0");
    expect(media).not.toHaveAttribute("aria-pressed");
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(store.getState().railTool).toBe("effects");
    expect(screen.getByRole("button", { name: "Effects" })).toHaveAttribute("aria-expanded", "true");
    expect(media).toHaveAttribute("aria-expanded", "false");
    await user.click(media);
    expect(store.getState().railTool).toBe("media");
    expect(media).toHaveAttribute("aria-expanded", "true");
  });
});

describe("MediaPanel: add at the playhead", () => {
  const clips = () => store.getState().project!.sequence.clips;
  const tracks = () => store.getState().project!.sequence.tracks;

  it("double-click adds the media at the playhead with its linked sound, as one undo step, and selects it", async () => {
    const user = userEvent.setup();
    act(() => store.getState().seek(0));
    const before = { clips: clips().length, tracks: tracks().length };
    const drags = vi.fn();
    row("harbor.mp4").addEventListener("dragstart", drags);
    await user.dblClick(row("harbor.mp4"));
    expect(drags).not.toHaveBeenCalled();
    const added = clips().filter((c) => c.assetId === "m-harbor");
    // V1, V2, A1 and A2 are busy at 0:00, so new V3 and A3 rows are made, as a drop would.
    expect(added).toHaveLength(2);
    expect(added.every((c) => c.start === 0)).toBe(true);
    expect(added[0]!.linkId).toBeDefined();
    expect(added[0]!.linkId).toBe(added[1]!.linkId);
    expect(tracks().map((t) => t.ref)).toEqual(["V3", "V2", "V1", "A1", "A2", "A3"]);
    expect(store.getState().selectedClipIds.sort()).toEqual(added.map((c) => c.id).sort());
    expect(store.getState().toast).toMatchObject({ text: "Added harbor.mp4 at 0:00", undoable: true });
    // The timeline shows again, not the Source preview the clicks opened.
    expect(store.getState().playTarget).toBe("timeline");
    // One undo removes the clips and the rows made for them.
    await act(() => store.getState().undo());
    expect(clips().length).toBe(before.clips);
    expect(tracks().length).toBe(before.tracks);
  });

  it("adds at the playhead, not at the start", async () => {
    const user = userEvent.setup();
    act(() => store.getState().seek(90));
    await user.dblClick(row("product.mp4"));
    const added = clips().filter((c) => c.assetId === "m-product" && c.start === 90);
    // product.mp4 has no sound: picture only, no link.
    expect(added).toHaveLength(1);
    expect(added[0]!.linkId).toBeUndefined();
    expect(store.getState().selectedClipIds).toEqual([added[0]!.id]);
  });

  it("Enter on a focused row adds it; single click still only previews", async () => {
    const user = userEvent.setup();
    const before = clips().length;
    await user.click(row("harbor.mp4"));
    expect(clips().length).toBe(before);
    expect(store.getState().playTarget).toBe("source");
    expect(row("harbor.mp4")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(clips().filter((c) => c.assetId === "m-harbor")).toHaveLength(2);
  });

  it("refuses with the drag path's reason when there's no room", async () => {
    const user = userEvent.setup();
    // Eight picture rows, all locked: there's nowhere to put a picture, and no room for a new row.
    act(() => {
      const p = store.getState().project!;
      const locked = (n: number) => ({ id: `t-v${n}`, ref: `V${n}`, role: "video" as const, initialRole: "video" as const, hidden: false, muted: false, locked: true, soloed: false, color: null });
      const pictures = [8, 7, 6, 5, 4, 3, 2, 1].map(locked);
      store.setState({ project: { ...p, sequence: { ...p.sequence, tracks: [...pictures, ...p.sequence.tracks.filter((t) => t.ref.startsWith("A"))] } } });
    });
    const before = clips().length;
    await user.dblClick(row("harbor.mp4"));
    expect(clips().length).toBe(before);
    expect(store.getState().toast).toMatchObject({ text: "No free video track there, and 8 video tracks is the limit.", undoable: false });
  });

  it("refuses missing media with its reason", async () => {
    const user = userEvent.setup();
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-harbor" ? { ...m, status: "missing" as const, statusDetail: "Not found at media/harbor.mp4." } : m)) } });
    });
    const before = clips().length;
    await user.dblClick(row("harbor.mp4"));
    expect(clips().length).toBe(before);
    expect(store.getState().toast?.text).toBe("harbor.mp4 can’t be added. Not found at media/harbor.mp4.");
  });

  it("offers Copy into workspace for outside media that previews once it is picked, since export still can't read it", () => {
    Object.assign(client, { copyMediaIn: vi.fn() });
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-harbor" ? { ...m, status: "ready" as const, outside: true as const } : m)) } });
    });
    const copy = () => screen.queryByRole("button", { name: "Copy into workspace" });
    act(() => store.getState().selectAsset("m-harbor"));
    expect(copy()).toBeInTheDocument();
    act(() => store.getState().selectAsset("m-beach"));
    expect(copy()).toBeNull();
  });

  it("offers Copy into workspace for media outside it and Locate for a missing file, and shows the relinked media", async () => {
    const user = userEvent.setup();
    const set = (id: string, patch: object) =>
      act(() => {
        const p = store.getState().project!;
        store.setState({ project: { ...p, media: p.media.map((m) => (m.id === id ? { ...m, ...patch } : m)) } });
      });
    set("m-harbor", { status: "noPreview", statusDetail: "outside" });
    set("m-beach", { status: "missing", statusDetail: "gone" });
    // A client that can't do either offers nothing.
    const pick = (id: string) => act(() => store.getState().selectAsset(id));
    pick("m-harbor");
    expect(foot()).toHaveTextContent("harbor.mp4");
    expect(within(foot()!).queryByRole("button")).toBeNull();
    const fixed = (id: string) => ({ ...store.getState().project!.media.find((m) => m.id === id)!, status: "ready" as const, statusDetail: undefined });
    const copyMediaIn = vi.fn(async (_p: string, id: string) => fixed(id));
    const locateMedia = vi.fn(async (_p: string, id: string) => fixed(id));
    Object.assign(client, { copyMediaIn, locateMedia });
    set("m-harbor", {}); // re-render with the new client abilities
    const selected = store.getState().selectedAssetId;
    await user.click(within(foot()!).getByRole("button", { name: "Copy into workspace" }));
    expect(copyMediaIn).toHaveBeenCalledWith("p-walkthrough", "m-harbor");
    expect(store.getState().project!.media.find((m) => m.id === "m-harbor")!.status).toBe("ready");
    expect(store.getState().toast?.text).toBe("Copied harbor.mp4 into the workspace. It plays and exports from there.");
    expect(store.getState().selectedAssetId).toBe(selected);
    // The next that needs help takes its place in the foot, though it isn't picked.
    expect(foot()).toHaveTextContent("beach-01.mov");
    pick("m-beach");
    await user.click(within(foot()!).getByRole("button", { name: "Locate" }));
    expect(locateMedia).toHaveBeenCalledWith("p-walkthrough", "m-beach");
    expect(foot()).toBeNull();
    // A file with other contents comes back as new media: it's added, and the missing one stays missing.
    set("m-beach", { status: "missing" });
    locateMedia.mockResolvedValueOnce({ ...fixed("m-beach"), id: "m-other", name: "other-take.mp4" });
    await user.click(within(foot()!).getByRole("button", { name: "Locate" }));
    expect(store.getState().toast?.text).toBe("other-take.mp4 isn’t the same file as beach-01.mov, so beach-01.mov is still missing. other-take.mp4 was added to Media.");
    expect(store.getState().project!.media.find((m) => m.id === "m-beach")!.status).toBe("missing");
    expect(row("other-take.mp4")).toBeInTheDocument();
    // Picking it again: it's already there. Missing itself, it is found by that.
    set("m-beach", { status: "missing" });
    set("m-other", { status: "missing" });
    locateMedia.mockResolvedValueOnce({ ...fixed("m-beach"), id: "m-other", name: "other-take.mp4" });
    await user.click(within(foot()!).getByRole("button", { name: "Locate" }));
    expect(store.getState().toast?.text).toBe("other-take.mp4 isn’t the same file as beach-01.mov, so beach-01.mov is still missing. other-take.mp4 is already in Media.");
    expect(store.getState().project!.media.find((m) => m.id === "m-other")!.status).toBe("ready");
    expect(store.getState().project!.media.filter((m) => m.id === "m-other")).toHaveLength(1);
    // A refusal says why, in the app's words.
    locateMedia.mockRejectedValueOnce(EngineError.own("media", "b.mp4 is outside the workspace."));
    vi.spyOn(console, "warn").mockImplementation(() => {});
    await user.click(within(foot()!).getByRole("button", { name: "Locate" }));
    expect(store.getState().toast?.text).toBe("b.mp4 is outside the workspace.");
  });

  it("says why media outside the workspace can't be previewed or exported, and still adds it (an agent's engine may)", async () => {
    const user = userEvent.setup();
    const why = "Preview and export in this app can’t read files outside C:\\Tomada. Choose Copy into workspace in Media to use it.";
    Object.assign(client, { copyMediaIn: vi.fn() });
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-harbor" ? { ...m, status: "noPreview" as const, statusDetail: why } : m)) } });
    });
    // A short status, the same in list and grid (UX); the whole sentence is in the foot, and the item's description.
    expect(screen.getByRole("listbox")).toHaveAttribute("data-view", "grid");
    expect(within(row("harbor.mp4")).getByText("Outside workspace")).toBeInTheDocument();
    expect(row("harbor.mp4")).toHaveAccessibleDescription(why);
    // Said once: the description isn't also part of the name.
    expect(row("harbor.mp4")).toHaveAccessibleName(expect.not.stringContaining("can’t read files"));
    // Explained in the one foot before it is picked, as the first that needs help; its button is a Tab away.
    expect(foot()).toHaveTextContent(`harbor.mp4${why}`);
    expect(within(foot()!).getByRole("button", { name: "Copy into workspace" })).toBeInTheDocument();
    // Its name shows in the grid without pointing at it.
    expect(row("harbor.mp4")).toHaveAttribute("data-problem");
    expect(row("harbor.mp4").querySelector('[data-state="failed"]')).toHaveAttribute("title", "No preview");
    const gone = "Not found at D:\\Footage\\street.mov. Put it back, or choose Locate… to show where it is now.";
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.name === "street.mov" ? { ...m, status: "missing" as const, statusDetail: gone } : m)) } });
    });
    expect(within(row("street.mov")).getByText("Moved")).toBeInTheDocument();
    expect(row("street.mov")).toHaveAccessibleDescription(gone);
    await user.click(row("street.mov"));
    expect(foot()).toHaveTextContent(`street.mov${gone}`);
    const before = clips().length;
    await user.dblClick(row("harbor.mp4"));
    expect(clips().length).toBeGreaterThan(before);
  });

  it("Escape in the search box still clears the query while a file that needs help is explained", async () => {
    const user = userEvent.setup();
    act(() => {
      const p = store.getState().project!;
      store.setState({ project: { ...p, media: p.media.map((m) => (m.id === "m-harbor" ? { ...m, status: "missing" as const, statusDetail: "gone" } : m)) } });
    });
    const search = await openSearch(user);
    await user.type(search, "harbor");
    expect(foot()).not.toBeNull();
    fireEvent.keyDown(search, { key: "Escape" });
    expect(search).toHaveValue("");
  });

  it("below 220 px: a list whatever was chosen, with one-line names that keep the extension and what is on the timeline said in the name", () => {
    cleanup();
    const width = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(200);
    try {
      mount();
      const list = screen.getByRole("listbox");
      expect(list).toHaveAttribute("data-view", "list");
      const importButton = screen.getByRole("button", { name: "Import" });
      expect(importButton).toHaveAttribute("title", "Import");
      expect(importButton).not.toHaveTextContent("Import");
      // No room for its button: the search is there from the start.
      expect(screen.getByRole("searchbox", { name: "Search media" })).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Search media" })).toBeNull();
      const interview = row("street.mov");
      expect(within(interview).getByText(".mov")).toBeInTheDocument();
      expect(within(interview).getByText("street")).toBeInTheDocument();
      // Used: a dot on the picture, and the name and tooltip still say so; the thumbnail stays.
      expect(interview).toHaveAccessibleName(/On timeline/);
      expect(interview).toHaveAttribute("title", "street.mov, on the timeline");
      expect(interview.querySelector("[class*=used]")).not.toBeNull();
      expect(screen.queryByRole("button", { name: "Show as list" })).toBeNull();
      expect(interview.querySelector("[aria-hidden][class*=thumb]")).not.toBeNull();
    } finally {
      width.mockRestore();
    }
  });
});
