import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { DND_ASSET } from "../../../domain/dnd";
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

  it("a refused file gets a tile that says why, with Dismiss but no pointless Retry", async () => {
    const user = userEvent.setup({ applyAccept: false });
    const input = screen.getByTestId("media-import-input") as HTMLInputElement;
    await user.upload(input, new File(["x"], "x.toma"));
    const tile = (await screen.findByText("x.toma")).closest("li")!;
    expect(within(tile).getByText(/Open one project or choose media files\./)).toBeInTheDocument();
    expect(within(tile).queryByRole("button", { name: /Retry/ })).not.toBeInTheDocument();
    await user.click(within(tile).getByRole("button", { name: "Dismiss x.toma" }));
    expect(screen.queryByText("x.toma")).not.toBeInTheDocument();
  });

  it("imports files in the background: a tile at once, then the row", async () => {
    const user = userEvent.setup();
    let finish!: () => void;
    const url = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:new");
    const dur = vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(3);
    const load = vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    const gate = new Promise<void>((res) => (finish = res));
    // The browser probe finishes when the test says so.
    const src = vi.spyOn(HTMLMediaElement.prototype, "src", "set").mockImplementation(function (this: HTMLMediaElement) {
      void gate.then(() => this.onloadedmetadata?.(new Event("loadedmetadata")));
    });
    await user.upload(screen.getByTestId("media-import-input"), [new File(["x"], "new.mp4", { type: "video/mp4" })]);
    const tile = screen.getByText("new.mp4").closest("li")!;
    expect(within(tile).getByText(/Reading…|Waiting…/)).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /new\.mp4/ })).not.toBeInTheDocument();
    await act(async () => finish());
    expect(await screen.findByRole("option", { name: /new\.mp4/ })).toBeInTheDocument();
    expect(screen.queryByText("Reading…")).not.toBeInTheDocument();
    src.mockRestore();
    load.mockRestore();
    url.mockRestore();
    dur.mockRestore();
  });

  it("rows drag an asset payload", () => {
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), effectAllowed: "", types: [] };
    fireEvent.dragStart(row("product.mp4"), { dataTransfer });
    expect(JSON.parse(data.get(DND_ASSET)!)).toEqual({ assetId: "m-product" });
    expect(data.get("text/plain")).toBe("product.mp4");
    expect(dataTransfer.effectAllowed).toBe("copy");
  });
});

describe("ToolRail", () => {
  it("toggles the selected tool; Media is a disclosure for its panel", async () => {
    const user = userEvent.setup();
    const media = screen.getByRole("button", { name: "Media" });
    expect(media).toHaveAttribute("aria-expanded", "true");
    expect(media).toHaveAttribute("aria-controls", "media-panel");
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
