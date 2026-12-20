import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { useItemDrag } from "../../../app/dnd/itemDrag";
import { cancelPointer, clearHover, fileDrag, moveTo, pressOn } from "../../../test/itemDrag";
import { createEditorStore, StoreContext } from "../../../state/store";
import { MediaPanel } from "../MediaPanel";
import { ToolRail } from "../ToolRail";

let store: ReturnType<typeof createEditorStore>;
let client: FixtureClient;

beforeEach(async () => {
  client = new FixtureClient();
  store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <ToolRail />
      <MediaPanel />
    </StoreContext.Provider>,
  );
});

const options = () => screen.getAllByRole("option");
const row = (name: string) => screen.getByRole("option", { name: new RegExp(name.replace(".", "\\.")) });

describe("MediaPanel", () => {
  it("lists project media with durations", () => {
    expect(options()).toHaveLength(7);
    expect(within(row("product.mp4")).getByText("8 s")).toBeInTheDocument();
    expect(within(row("interview-b.mp4")).getByText("1 min 12 s")).toBeInTheDocument();
  });

  it("search filters by name and Escape clears", async () => {
    const user = userEvent.setup();
    const search = screen.getByRole("searchbox", { name: "Search media" });
    await user.type(search, "beach");
    expect(options()).toHaveLength(1);
    expect(row("beach-01.mov")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear search" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(search).toHaveValue("");
    expect(options()).toHaveLength(7);
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();
  });

  it("clicking a row previews it in the viewer as Source", async () => {
    const user = userEvent.setup();
    await user.click(row("harbor.mp4"));
    const s = store.getState();
    expect(s.playTarget).toBe("source");
    expect(s.source?.assetId).toBe("m-harbor");
    expect(row("harbor.mp4")).toHaveAttribute("aria-selected", "true");
  });

  it("arrow keys move selection and Enter previews", async () => {
    const user = userEvent.setup();
    await user.click(row("street.mov"));
    await user.keyboard("{ArrowDown}");
    expect(store.getState().selectedAssetId).toBe("m-interview");
    expect(row("interview-b.mp4")).toHaveFocus();
    expect(row("interview-b.mp4")).toHaveAttribute("tabindex", "0");
    await user.keyboard("{Enter}");
    expect(store.getState().source?.assetId).toBe("m-interview");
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
    await user.click(screen.getByRole("button", { name: /Sound/ }));
    expect(options()).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: /All media/ }));
    await user.click(screen.getByRole("button", { name: "Type filter: All types" }));
    await user.click(within(screen.getByRole("dialog", { name: "Type filter" })).getByRole("button", { name: "Audio" }));
    expect(options().map((o) => o.getAttribute("data-asset-id"))).toEqual(["m-music"]);
  });

  it("sorts by name", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Sort: Date added" }));
    await user.click(within(screen.getByRole("dialog", { name: "Sort" })).getByRole("button", { name: "Name" }));
    expect(options()[0]).toHaveAttribute("data-asset-id", "m-beach");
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
    expect(screen.getByText("Importing 1 file…")).toBeInTheDocument();
    await act(async () => finish());
    expect(row("new.mp4")).toBeInTheDocument();
    expect(screen.getByText("Imported 1 file.")).toBeInTheDocument();
  });

  it("rows start a pointer drag of the asset once the pointer moves a few pixels", () => {
    pressOn(row("product.mp4"), 10, 10);
    moveTo(null, 12, 11);
    expect(useItemDrag.getState().item).toBeNull();
    moveTo(null, 40, 10);
    expect(useItemDrag.getState()).toMatchObject({ source: "pointer", item: { kind: "asset", assetId: "m-product", label: "product.mp4", meta: "8 s" } });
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
    expect(screen.getByText("Drop to import")).toBeInTheDocument();
    await fileDrag({ type: "leave" });
    expect(panel()).not.toHaveAttribute("data-dropping");

    await fileDrag({ type: "enter", paths, x: 50, y: 50 }, () => row("product.mp4"));
    await fileDrag({ type: "over", x: 60, y: 60 });
    expect(await fileDrag({ type: "drop", paths, x: 60, y: 60 })).toBe(true);
    expect(importDroppedPaths).toHaveBeenCalledWith("p-walkthrough", paths);
    expect(panel()).not.toHaveAttribute("data-dropping");
    expect(await screen.findByText(/Imported 1 file/)).toBeInTheDocument();
    expect(screen.getByText(/wasn't imported/)).toHaveTextContent("notes.txt wasn't imported. Only media files can be imported.");
    expect(row("broll-1.mp4")).toBeInTheDocument();
  });

  it("without the desktop app, dropped paths are refused with a reason", async () => {
    await fileDrag({ type: "drop", paths: ["/tmp/a.mp4"], x: 5, y: 5 }, () => row("product.mp4"));
    expect(await screen.findByText(/wasn't imported/)).toHaveTextContent("a.mp4 wasn't imported. Dropped files can only be imported in the desktop app.");
  });
});

describe("ToolRail", () => {
  it("toggles the selected tool; Media is a disclosure for its panel", async () => {
    const user = userEvent.setup();
    const media = screen.getByRole("button", { name: "Media" });
    expect(media).toHaveAttribute("aria-expanded", "true");
    expect(media).toHaveAttribute("aria-controls", "stack-left-0");
    expect(media).not.toHaveAttribute("aria-pressed");
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(store.getState().railTool).toBe("effects");
    expect(screen.getByRole("button", { name: "Effects" })).toHaveAttribute("aria-pressed", "true");
    expect(media).toHaveAttribute("aria-expanded", "false");
    await user.click(media);
    expect(store.getState().railTool).toBe("media");
    expect(media).toHaveAttribute("aria-expanded", "true");
  });
});
