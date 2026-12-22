import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { layersOf } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { createEditorStore, StoreContext, useEditor } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { LayerPicker } from "../../viewer/LayerPicker";
import type { Box } from "../../viewer/layerBoxes";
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
const BOXES: Record<string, Box> = { "line-are-3": { x0: 400, y0: 100, x1: 600, y1: 200 }, "line-we-2": { x0: 100, y0: 100, x1: 300, y1: 200 }, "shade-1": { x0: 0, y0: 0, x1: 1920, y1: 500 }, "under-1": { x0: 700, y0: 700, x1: 900, y1: 800 } };

async function setup(blocked: string | null = null, raw: object[] = RAW) {
  const client = new FixtureClient();
  if (blocked) client.unsupported = (cap) => (cap === "layerState" ? blocked : null);
  const layerBox = vi.fn(async (_p: string, id: string, _frame: number) => BOXES[id] ?? null);
  Object.assign(client, { layerBox });
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  kept.sequence.layers = layersOf(raw, FPS, 960);
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  store.setState({ frame: 60, zoom: 8 });
  function App() {
    const now = useEditor((s) => s.project)!;
    const at = useEditor((s) => s.frame);
    return (
      <>
        <Timeline />
        <PropertiesPanel />
        <LayerPicker project={now} frame={at} />
      </>
    );
  }
  render(
    <StoreContext.Provider value={store}>
      <App />
    </StoreContext.Provider>,
  );
  /** The project as an agent's edit left it. */
  const agent = async (now: object[]) => {
    Object.assign(client, { changedElsewhere: async () => true });
    kept.sequence.layers = layersOf(now, FPS, 960);
    await act(async () => void (await store.getState().syncExternal()));
  };
  return { store, layerBox, agent, client };
}
/** A click in the picture, at a canvas pixel. */
const click = (x: number, y: number) => {
  const picker = document.querySelector<HTMLElement>("[data-layer-picker]")!;
  picker.getBoundingClientRect = () => ({ left: 0, top: 0, width: 1920, height: 1080 }) as DOMRect;
  fireEvent.pointerDown(picker, { button: 0, clientX: x, clientY: y });
};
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
    expect(screen.getByText("Group · 3 layers · 0:01.0 – 0:03.3")).toBeInTheDocument();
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
    const later = { ...RAW[0], id: "badge", start: "10", duration: "1" };
    const first = { ...RAW[0], duration: "2" };
    const { store } = await setup(null, [first, later]);
    const hidden = () => store.getState().project!.sequence.layers!.filter((l) => l.hidden).map((l) => l.id);
    expect(document.querySelectorAll("[data-layer-row]")).toHaveLength(1);
    fireEvent.contextMenu(bar(/^Badge, graphic/), { button: 2, clientX: 300, clientY: 40 });
    fireEvent.click(within(screen.getByRole("menu", { name: "Badge" })).getByRole("menuitem", { name: "Hide" }));
    await vi.waitFor(() => expect(hidden()).toEqual(["badge"]));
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
    click(500, 150);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
    expect(layerBox.mock.calls[0]![1]).toBe("line-are-3");
    expect(store.getState().openLayerGroups).toHaveLength(1);
    expect(screen.getByText("Text · 0:01.5 – 0:03.3")).toBeInTheDocument();
    click(200, 150); // both of the word's layers, though only one shows now
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-we-hot-1", "line-we-2"]));
    click(1000, 900);
    expect(store.getState().selectedLayerIds).toEqual([]);
  });

  it("has a row for every layer, whatever track it was put below", async () => {
    const at = (el: HTMLElement) => parseFloat(el.closest<HTMLElement>("[class*=row]")!.style.top);
    const under = (n: number) => ({ id: `deep${n}x`, kind: "text", text: `UNDER ${n}`, x: 0, y: 0, start: "0", duration: "2", below_track: n });
    // The film's highest video track is V2: nothing is on tracks 5 and 9 (V6 and V10).
    await setup(null, [...RAW, under(9), under(5), under(1)]);
    const track = (ref: string) => parseFloat(document.querySelector<HTMLElement>(`[data-track-id="t-${ref}"]`)!.style.top);
    const tops = [at(bar(/^We are,/)), at(bar(/^UNDER 9,/)), at(bar(/^UNDER 5,/)), track("v2"), at(bar(/^UNDER 1,/)), track("v1"), at(bar(/^BEHIND,/)), track("a1")];
    expect(tops).toEqual([...tops].sort((a, b) => a - b));
    expect(new Set(tops).size).toBe(tops.length);
  });

  it("keeps a group selected and open through an agent's edit", async () => {
    const { store, agent } = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
    await agent([RAW[0]!, RAW[3]!, { ...RAW[3]!, id: "line-here-9", text: "here", x: 200 }]);
    expect(store.getState().selectedLayerIds).toEqual(["line-are-3", "line-here-9"]);
    expect(bar(/^are here, 2 layers/)).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText(/^Group · 2 layers/)).toBeInTheDocument();
  });

  it("asks the engine about the newest frame only while the playhead is scrubbed", async () => {
    const { store, layerBox } = await setup();
    fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
    await act(async () => {});
    layerBox.mockClear();
    let answer = () => {};
    layerBox.mockImplementation(() => new Promise((r) => (answer = () => r(BOXES["line-are-3"]!))));
    for (let f = 50; f < 90; f++) act(() => store.setState({ frame: f }));
    expect(layerBox).toHaveBeenCalledTimes(1); // one at a time
    await act(async () => answer());
    expect(layerBox).toHaveBeenCalledTimes(2);
    expect(layerBox.mock.calls[1]![2]).toBe(89);
  });

  it("gives way to anything selected while a click is being worked out", async () => {
    const { store, layerBox } = await setup();
    let answer = () => {};
    layerBox.mockImplementation((_p, id) => new Promise((r) => (answer = () => r(BOXES[id] ?? null))));
    click(500, 150);
    act(() => store.getState().selectClips(["c-street"]));
    await act(async () => answer());
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(store.getState().selectedLayerIds).toEqual([]);
  });

  it("doesn't pick a layer behind footage that covers it, and does where the footage is see-through", async () => {
    const { store } = await setup(null, [RAW[4]!]);
    act(() => store.setState({ frame: 30 }));
    click(800, 750);
    await act(async () => {});
    expect(store.getState().selectedLayerIds).toEqual([]);
    // Words that stick out from behind a smaller picture are picked where they do, and only there.
    const whole = store.getState().project!;
    const w = whole.sequence.frame.width;
    act(() => store.setState({ project: { ...whole, sequence: { ...whole.sequence, clips: whole.sequence.clips.map((c) => ({ ...c, transform: { ...c.transform, x: (800 * w) / 1920 - w, y: 0 } as never })) } } }));
    click(750, 750);
    await act(async () => {});
    expect(store.getState().selectedLayerIds).toEqual([]);
    click(850, 750);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["under-1"]));
    act(() => (store.setState({ project: whole }), store.getState().selectLayers([])));
    const p = store.getState().project!;
    act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, clips: p.sequence.clips.map((c) => ({ ...c, seeThrough: true as const })) } } }));
    click(800, 750);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["under-1"]));
  });

  it("outlines the group round a word selected in it", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^are, text/), { button: 0 });
    await vi.waitFor(() => expect(document.querySelector<HTMLElement>("[data-layer-group-box]")).not.toBeNull());
    const [one, group] = ["[data-layer-box]", "[data-layer-group-box]"].map((q) => document.querySelector<HTMLElement>(q)!.style.left);
    expect([parseFloat(one!), parseFloat(group!)].map((v) => Math.round((v / 100) * 1920))).toEqual([400, 100]);
    fireEvent.pointerDown(bar(/^We are,/), { button: 0 });
    await act(async () => {});
    expect(document.querySelector("[data-layer-group-box]")).toBeNull();
  });

  it("puts the box round all of a big group, not its topmost layers only", async () => {
    const parts = Array.from({ length: 20 }, (_, i) => ({ id: `big-part${i}x-a`, kind: "vector", x: 0, y: 0, start: "0", duration: "9" }));
    const { layerBox } = await setup(null, parts);
    layerBox.mockImplementation(async (_p, id) => ({ x0: 1900 - 90 * Number(/part(\d+)/.exec(id)![1]), y0: 0, x1: 1920, y1: 10 }));
    fireEvent.pointerDown(bar(/, 20 layers/), { button: 0 });
    await vi.waitFor(() => expect(layerBox).toHaveBeenCalledTimes(20));
    await act(async () => {});
    expect(parseFloat(document.querySelector<HTMLElement>("[data-layer-box]")!.style.left)).toBeCloseTo((190 / 1920) * 100, 3);
  });

  it("tints the room of an open group behind its contents", async () => {
    await setup();
    expect(document.querySelector("[data-layer-area]")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    const area = document.querySelector<HTMLElement>("[data-layer-area]")!;
    const row = bar(/^We are,/).closest<HTMLElement>("[data-layer-row]")!;
    expect(parseFloat(area.style.height)).toBe(2 * 36);
    expect(parseFloat(area.style.top)).toBeGreaterThan(parseFloat(row.style.top));
  });

  it("says on the bar itself whether it is open, and keeps the keyboard's place when it scrolls away", async () => {
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(300);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
    try {
      await setup();
      const line = bar(/^We are, 3 layers/);
      expect(line).toHaveAttribute("aria-expanded", "false");
      act(() => line.focus());
      fireEvent.keyDown(line, { key: "ArrowRight" });
      expect(line).toHaveAttribute("aria-expanded", "true");
      expect(bar(/^are, text/)).not.toHaveAttribute("aria-expanded");
      const scroller = document.querySelector<HTMLElement>("[data-timeline-scroller]")!;
      scroller.scrollTop = 9000;
      scroller.scrollLeft = 9000;
      fireEvent.scroll(scroller);
      expect(screen.queryByRole("button", { name: /^Shade, graphic/ })).toBeNull();
      expect(document.activeElement).toBe(line);
    } finally {
      vi.restoreAllMocks();
    }
  });

  it("clears the selection on an empty part of a row, and leaves it alone while something is picked for the agent", async () => {
    const { store } = await setup();
    const lane = bar(/^We are,/).parentElement!;
    fireEvent.pointerDown(bar(/^We are,/), { button: 0 });
    fireEvent.pointerDown(lane, { button: 0 });
    expect(store.getState().selectedLayerIds).toEqual([]);
    act(() => store.getState().selectClips(["c-street"]));
    act(() => store.setState({ picking: { chatId: "c" } }));
    fireEvent.pointerDown(bar(/^We are,/), { button: 0 });
    fireEvent.pointerDown(lane, { button: 0 });
    fireEvent.contextMenu(bar(/^We are,/), { button: 2 });
    click(500, 150);
    await act(async () => {});
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("shows a word's values, its animation and its group, and a group's contents", async () => {
    const moving = { ...RAW[1]!, motion: { start: "1", duration: "1/3", opacity: { base: 0, tracks: [{ amount: 1, start: "0", duration: "1/10" }] }, depth: { base: -0.012, tracks: [{ amount: 0.012, start: "0", duration: "2/5" }] }, projection: { focal: 1000, vanish_x: 10, vanish_y: -999518 } } };
    const { store } = await setup(null, [RAW[0]!, moving, { ...RAW[2]!, scale: 0.5, motion: { ...moving.motion, ...RAW[2]!.motion, opacity: undefined } }, RAW[3]!]);
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^We, 2 layers/), { button: 0 });
    expect(screen.getByText("Text · 0:01.0 – 0:03.3")).toBeInTheDocument();
    expect(screen.getByText("Scale").nextElementSibling).toHaveTextContent("50 %");
    expect(within(screen.getByRole("list", { name: "Animation" })).getAllByRole("listitem").map((i) => i.textContent)).toEqual(["Fades in0:01.0", "Moves up into place0:01.0", "Orange, then white0:01.3"]);
    fireEvent.click(screen.getByRole("button", { name: "We are" })); // the link to its group
    expect(store.getState().selectedLayerIds).toHaveLength(3);
    const inside = within(screen.getByRole("list", { name: "In this group" }));
    expect(inside.getAllByRole("button").map((b) => b.textContent)).toEqual(["We2", "are"]);
    expect(screen.getByText("Position").nextElementSibling).toHaveTextContent("X 10 pxY 20 px");
    expect(screen.getByText("Scale").nextElementSibling).toHaveTextContent("Mixed");
    fireEvent.click(inside.getByRole("button", { name: "are" }));
    expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]);
  });
});
