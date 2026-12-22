import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { layersOf } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { LayerPicker, type Box } from "../../viewer/LayerPicker";
import { Timeline } from "../Timeline";

const FPS = { n: 30n, d: 1n };
/** As project_status has them: a motion's own time, a layer's own, and one with neither. */
const RAW = [
  { id: "shade-1", kind: "vector", x: 0, y: 0, opacity: 0.7, start: "1" },
  { id: "line-we-hot-1", kind: "text", text: "We", color: "#ff6a4d", size_px: 124, x: 10, y: 20, opacity: 1, motion: { start: "1", duration: "1/3" } },
  { id: "line-we-2", kind: "text", text: "We", color: "#ffffff", size_px: 124, x: 10, y: 20, opacity: 1, motion: { start: "4/3", duration: "2" } },
  { id: "line-are-3", kind: "text", text: "are", color: "#ffffff", size_px: 124, x: 90, y: 20, opacity: 1, motion: { start: "3/2", duration: "11/6" } },
  { id: "under-1", kind: "text", text: "BEHIND", x: 0, y: 0, start: "0", duration: "2", below_track: 0 },
];
const BOXES: Record<string, Box> = { "line-are-3": { x0: 400, y0: 100, x1: 600, y1: 200 }, "line-we-2": { x0: 100, y0: 100, x1: 300, y1: 200 }, "shade-1": { x0: 0, y0: 0, x1: 1920, y1: 500 } };

async function setup(blocked: string | null = null, raw: object[] = RAW) {
  const client = new FixtureClient();
  if (blocked) client.unsupported = (cap) => (cap === "layerState" ? blocked : null);
  const layerBox = vi.fn(async (_p: string, id: string) => BOXES[id] ?? null);
  Object.assign(client, { layerBox });
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  kept.sequence.layers = layersOf(raw, FPS, 960);
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const project = store.getState().project!;
  store.setState({ frame: 60, zoom: 8 });
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
      <LayerPicker project={project} frame={60} />
    </StoreContext.Provider>,
  );
  return { store, layerBox };
}
const bar = (name: RegExp) => screen.getByRole("button", { name });

describe("text and graphics on the timeline", () => {
  it("reads a layer's time as the engine does", () => {
    expect(layersOf(RAW, FPS, 960).map((l) => [l.start, l.end])).toEqual([[30, 960], [30, 40], [40, 100], [45, 100], [0, 60]]);
  });

  it("shows groups that open into their words, over the tracks they are drawn over", async () => {
    await setup();
    const top = (el: HTMLElement) => parseFloat(el.closest<HTMLElement>("[class*=row]")!.style.top);
    const line = bar(/^We are, 3 layers/);
    expect(top(line)).toBeLessThan(top(bar(/^Shade, graphic/)));
    const tracks = [...document.querySelectorAll<HTMLElement>("[data-track-id]")].map((r) => parseFloat(r.style.top));
    expect(top(bar(/^Shade, graphic/))).toBeLessThan(Math.min(...tracks));
    expect(screen.queryByRole("button", { name: /^are, text/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    expect(top(bar(/^We, 2 layers/))).toBeLessThan(top(bar(/^are, text/)));
  });

  it("selects one thing at a time: a group, or clips", async () => {
    const { store } = await setup();
    fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
    expect(store.getState().selectedLayerIds).toEqual(["line-we-hot-1", "line-we-2", "line-are-3"]);
    expect(screen.getByRole("heading", { name: "We are" })).toBeInTheDocument();
    expect(screen.getByText("Group of 3 layers")).toBeInTheDocument();
    act(() => store.getState().selectClips(["c-street"]));
    expect(store.getState().selectedLayerIds).toEqual([]);
  });

  it("has a track's eye and lock on every row; a group's act on all in it, and its rows say so", async () => {
    const { store } = await setup();
    const state = (key: "hidden" | "locked") => store.getState().project!.sequence.layers!.filter((l) => l[key]).map((l) => l.id);
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    for (const row of document.querySelectorAll("[data-layer-row]")) expect([...row.querySelectorAll("[data-slot]")].map((b) => b.getAttribute("data-slot"))).toEqual(["state", "lock"]);

    fireEvent.click(bar(/^Hide We are$/));
    await vi.waitFor(() => expect(state("hidden")).toEqual(["line-we-hot-1", "line-we-2", "line-are-3"]));
    expect(bar(/^are, text.*, hidden$/)).toHaveAttribute("data-hidden");
    expect(bar(/^Show are$/)).toHaveAttribute("title", "Hidden with We are. Show only are");
    fireEvent.click(bar(/^Show are$/));
    await vi.waitFor(() => expect(state("hidden")).toEqual(["line-we-hot-1", "line-we-2"]));
    expect(bar(/^Hide We are$/)).toHaveAttribute("aria-pressed", "mixed");
    await act(() => store.getState().undo());
    expect(state("hidden")).toHaveLength(3);

    fireEvent.click(bar(/^Lock We are$/));
    await vi.waitFor(() => expect(state("locked")).toHaveLength(3));
  });

  it("hides one group of a shared row from its right-click menu and from Properties", async () => {
    const later = { ...RAW[0], id: "badge-1", start: "10", duration: "1" };
    const first = { ...RAW[0], duration: "2" };
    const { store } = await setup(null, [first, later]);
    const hidden = () => store.getState().project!.sequence.layers!.filter((l) => l.hidden).map((l) => l.id);
    expect(document.querySelectorAll("[data-layer-row]")).toHaveLength(1);
    fireEvent.contextMenu(bar(/^Badge, graphic/), { button: 2, clientX: 300, clientY: 40 });
    fireEvent.click(within(screen.getByRole("menu", { name: "Badge" })).getByRole("menuitem", { name: "Hide" }));
    await vi.waitFor(() => expect(hidden()).toEqual(["badge-1"]));
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(bar(/^Show Badge$/)); // Properties: the bar is selected
    await vi.waitFor(() => expect(hidden()).toEqual([]));
    fireEvent.click(bar(/^Hide all 2 on this row$/));
    await vi.waitFor(() => expect(hidden()).toHaveLength(2));
  });

  it("shows them unavailable with the reason while the engine can't store them", async () => {
    const { store } = await setup("Not yet.");
    const eye = bar(/^Hide We are$/);
    expect(eye).toHaveAttribute("aria-disabled", "true");
    expect(eye).toHaveAttribute("title", "Not yet.");
    fireEvent.click(eye);
    fireEvent.contextMenu(bar(/^We are, 3 layers/), { button: 2 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Lock" }));
    expect(screen.getByText("Not yet.")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(store.getState().project!.sequence.layers!.some((l) => l.hidden || l.locked)).toBe(false);
  });

  it("finds what is clicked in the picture, topmost first, opens its group and says what it is", async () => {
    const { store, layerBox } = await setup();
    const picker = document.querySelector<HTMLElement>("[data-layer-picker]")!;
    picker.getBoundingClientRect = () => ({ left: 0, top: 0, width: 1920, height: 1080 }) as DOMRect;
    const click = (x: number, y: number) => fireEvent.pointerDown(picker, { button: 0, clientX: x, clientY: y });
    click(500, 150);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
    expect(layerBox.mock.calls.map((c) => c[1])).toEqual(["line-are-3"]);
    expect(store.getState().openLayerGroups).toHaveLength(1);
    expect(screen.getByText("Text in We are")).toBeInTheDocument();
    click(200, 150); // both of the word's layers, though only one shows now
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-we-hot-1", "line-we-2"]));
    click(1000, 900);
    expect(store.getState().selectedLayerIds).toEqual([]);
  });
});
