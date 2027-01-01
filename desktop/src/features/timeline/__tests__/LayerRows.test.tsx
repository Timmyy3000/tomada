import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { layerGroupsOf, layersOf } from "../../../adapter/engine/mapping";
import type { EngineLayerGroup } from "../../../adapter/engine/wire";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { createEditorStore, selectActiveChat, StoreContext, useEditor } from "../../../state/store";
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

async function setup(blocked: string | null = null, raw: object[] = RAW, groups: EngineLayerGroup[] = []) {
  const client = new FixtureClient();
  if (blocked) client.unsupported = (cap) => (cap === "layerState" ? blocked : null);
  const layerBox = vi.fn(async (_p: string, id: string, _frame: number) => BOXES[id] ?? null);
  Object.assign(client, { layerBox });
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  kept.sequence.layerGroups = layerGroupsOf(groups, FPS);
  kept.sequence.layers = layersOf(raw, FPS, 960, kept.sequence.layerGroups);
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  store.setState({ frame: 60, zoom: 8 });
  let setDrawn = (_: boolean) => {};
  function App() {
    const [isDrawn, set] = useState(true);
    setDrawn = set;
    const now = useEditor((s) => s.project)!;
    const at = useEditor((s) => s.frame);
    return (
      <>
        <Timeline />
        <PropertiesPanel />
        <LayerPicker project={now} frame={at} drawn={isDrawn} />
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
  return { store, layerBox, agent, client, drawn: (is: boolean) => act(() => setDrawn(is)) };
}
/** A click in the picture, at a canvas pixel. */
const click = (x: number, y: number) => {
  const picker = document.querySelector<HTMLElement>("[data-layer-picker]")!;
  picker.getBoundingClientRect = () => ({ left: 0, top: 0, width: 1920, height: 1080 }) as DOMRect;
  fireEvent.pointerDown(picker, { button: 0, clientX: x, clientY: y });
};
const bar = (name: RegExp) => screen.getByRole("button", { name });
/** An item of the menu in Properties' head. */
const more = (name: string) => {
  if (!screen.queryByRole("menu")) fireEvent.click(bar(/^More for (?!timeline)/));
  return screen.getByRole("menuitem", { name });
};
const pick = async (name: string) => {
  const item = more(name);
  await act(async () => void fireEvent.click(item));
};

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
    expect(screen.getByText("2 words, 0:01.0 to 0:03.3")).toBeInTheDocument();
    act(() => store.getState().selectClips(["c-street"]));
    expect(store.getState().selectedLayerIds).toEqual([]);
  });

  it("has a track's eye on every row, or its lock; a group's act on all in it, and its rows say so", async () => {
    const { store } = await setup();
    const state = (key: "hidden" | "locked") => store.getState().project!.sequence.layers!.filter((l) => l[key]).map((l) => l.id);
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    for (const row of document.querySelectorAll("[data-layer-row]")) expect([...row.querySelectorAll("[data-slot]")].map((b) => b.getAttribute("data-slot"))).toEqual(["state"]);

    fireEvent.click(bar(/^Hide We are$/));
    await vi.waitFor(() => expect(state("hidden")).toEqual(["line-we-hot-1", "line-we-2", "line-are-3"]));
    expect(bar(/^are, text.*, hidden$/)).toHaveAttribute("data-hidden");
    expect(bar(/^Show are$/)).toHaveAttribute("title", "Hidden with We are. Show only are");
    fireEvent.click(bar(/^Show are$/));
    await vi.waitFor(() => expect(state("hidden")).toEqual(["line-we-hot-1", "line-we-2"]));
    expect(bar(/^Hide We are$/)).toHaveAttribute("aria-pressed", "mixed");
    await act(() => store.getState().undo());
    expect(state("hidden")).toHaveLength(3);

    fireEvent.click(bar(/^Row of We are$/));
    fireEvent.click(screen.getByRole("menuitem", { name: "Lock" }));
    await vi.waitFor(() => expect(state("locked")).toHaveLength(3));
    // The lock stands in the eye's place, and lets go of all of it.
    expect(bar(/^Row of We are$/)).toHaveFocus();
    fireEvent.click(bar(/^Unlock We are$/));
    await vi.waitFor(() => expect(state("locked")).toHaveLength(0));
  });

  it("hides one group of a shared row from its right-click menu and from Properties", async () => {
    const later = { ...RAW[0], id: "badge", start: "10", duration: "1" };
    const first = { ...RAW[0], duration: "2" };
    const { store } = await setup(null, [first, later]);
    const hidden = () => store.getState().project!.sequence.layers!.filter((l) => l.hidden).map((l) => l.id);
    expect(document.querySelectorAll("[data-layer-row]")).toHaveLength(1);
    fireEvent.contextMenu(bar(/^Badge, graphic/), { button: 2, clientX: 300, clientY: 40 });
    fireEvent.click(within(screen.getByRole("menu", { name: "Badge" })).getByRole("menuitem", { name: "Hide" }));
    expect(bar(/^Badge, graphic/)).toHaveFocus();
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
    expect(screen.getByRole("menuitem", { name: "Lock" })).toHaveAttribute("title", "Not yet.");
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
    expect(screen.getByText("Text, 0:01.5 to 0:03.3")).toBeInTheDocument();
    click(200, 150); // both of the word's layers, though only one shows now
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-we-hot-1", "line-we-2"]));
    click(1000, 900);
    expect(store.getState().selectedLayerIds).toEqual([]);
  });

  it("says that a text is held in a 3D scene, lets no hand drag it, and lets go of it", async () => {
    const room = { id: "room", kind: "scene", start: "0", duration: "8", scene: { parts: { cup: { model: "m" } } } };
    const { store } = await setup(null, [room, ...RAW.map((l) => (l.id === "line-are-3" ? { ...l, follow: { scene: "room", at: [0, 1, 0], unit: 100 } } : l))]);
    const edit = vi.spyOn(store.getState().client, "applyEdit");
    click(500, 150);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
    await vi.waitFor(() => expect(document.querySelector("[data-layer-box]")).not.toBeNull());
    expect(document.querySelectorAll("[data-corner], [data-turn], [data-editable]")).toHaveLength(0);
    // Its place is the camera's to say: no numbers for it, but its size can change.
    expect(screen.queryByRole("textbox", { name: "Position X in pixels" })).toBeNull();
    expect(screen.getByRole("textbox", { name: "Size in pixels" })).toBeEnabled();
    expect(screen.getByText(/^It stays at its point in the 3D scene as the camera moves\./)).toBeInTheDocument();
    click(500, 150);
    fireEvent.pointerMove(window, { clientX: 560, clientY: 190, buttons: 1 });
    fireEvent.pointerUp(window, { clientX: 560, clientY: 190 });
    expect(store.getState().toast?.text).toMatch(/^It’s held at a point in a 3D scene, so it can’t be dragged\./);
    expect(edit).not.toHaveBeenCalled();
    expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]);
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "Let go" })));
    expect(edit).toHaveBeenCalledTimes(1);
    expect(store.getState().project!.sequence.layers!.find((l) => l.id === "line-are-3")!.holds).toBeUndefined();
    expect(screen.queryByRole("button", { name: "Let go" })).toBeNull();
    expect(screen.getByRole("textbox", { name: "Position X in pixels" })).toBeEnabled();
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
    expect(screen.getByText(/^2 words/)).toBeInTheDocument();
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

  it("makes every row taller with Alt+scroll, and keeps that for the project", async () => {
    const { store } = await setup();
    const tall = () => [...document.querySelectorAll<HTMLElement>("[data-layer-row], [data-track-id]")].map((r) => parseFloat(r.style.height)).filter(Boolean);
    const usual = tall();
    fireEvent.wheel(screen.getByTestId("timeline-scroller"), { deltaY: -400, altKey: true });
    expect(store.getState().rowScale).toBeCloseTo(1.82, 1);
    expect(store.getState().zoom).toBe(8);
    expect(tall().every((h, i) => h > usual[i]!)).toBe(true);
    // Another project has its own; back in this one it is as it was left.
    const now = store.getState().rowScale;
    act(() => store.setState({ rowScale: 1 }));
    await act(async () => store.getState().openProject("p-walkthrough"));
    expect(store.getState().rowScale).toBe(now);
    act(() => store.getState().setRowScale(1));
  });

  it("shows on the timeline what was clicked in the viewer, footage too, with a box round it there", async () => {
    const { store } = await setup();
    const scroller = screen.getByTestId("timeline-scroller");
    Object.defineProperty(scroller, "clientHeight", { value: 70 });
    Object.defineProperty(scroller, "clientWidth", { value: 800 });
    click(500, 150);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
    await vi.waitFor(() => expect(scroller.scrollTop).toBeGreaterThan(0));
    expect(document.querySelector("[data-clip-box]")).toBeNull();
    // Where no text or graphic is, the clip on top.
    click(1500, 1000);
    await vi.waitFor(() => expect(store.getState().selectedClipIds.length).toBeGreaterThan(0));
    const { sequence } = store.getState().project!;
    const clip = sequence.clips.find((c) => c.id === store.getState().selectedClipIds[0])!;
    expect(sequence.tracks.find((t) => t.id === clip.trackId)!.ref).toMatch(/^V/);
    expect(document.querySelector("[data-clip-box]")).toHaveAttribute("data-clip-box", clip.id);
    // Also on a frame with no text or graphic at all.
    act(() => (store.setState({ project: { ...store.getState().project!, sequence: { ...sequence, layers: [] } } }), store.getState().selectClips([])));
    click(1500, 1000);
    await vi.waitFor(() => expect(store.getState().selectedClipIds).toContain(clip.id));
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
    expect(parseFloat(area.style.height)).toBe(4 + 2 * (24 + 3));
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
    act(() => store.getState().startPick());
    fireEvent.pointerDown(lane, { button: 0 });
    fireEvent.contextMenu(bar(/^Pick We are,/), { button: 2 });
    click(500, 150);
    await act(async () => {});
    expect(store.getState().picking).not.toBeNull();
    fireEvent.pointerDown(bar(/^Pick We are,/), { button: 0 });
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  describe("picked for the agent", () => {
    const refs = (store: Awaited<ReturnType<typeof setup>>["store"]) => selectActiveChat(store.getState())!.draftReferences.map((r) => r.target);
    const we = [
      { id: "line-we-hot-1", words: "We", start: 30, end: 40 },
      { id: "line-we-2", words: "We", start: 40, end: 100 },
    ];
    const are = { id: "line-are-3", words: "are", start: 45, end: 100 };

    it("adds a group, a word in it, a graphic, one under a track or a whole row, each by its layers and their times", async () => {
      const { store } = await setup();
      fireEvent.keyDown(bar(/^We are,/), { key: "ArrowRight" });
      const press = (name: RegExp) => {
        act(() => store.getState().startPick());
        // Kept from the browser: the composer has the keyboard back, and the bar would take it.
        expect(fireEvent.pointerDown(bar(name), { button: 0 })).toBe(false);
        expect(store.getState().picking).toBeNull();
        return refs(store).at(-1);
      };
      expect(press(/^Pick We are,/)).toEqual({ kind: "layers", label: "We are", start: 30, end: 100, layers: [...we, are] });
      expect(press(/^Pick We,/)).toEqual({ kind: "layers", label: "We", start: 30, end: 100, layers: we });
      expect(press(/^Pick are,/)).toEqual({ kind: "layers", label: "are", start: 45, end: 100, layers: [are] });
      expect(press(/^Pick Shade,/)).toEqual({ kind: "layers", label: "Shade", start: 30, end: 960, layers: [{ id: "shade-1", start: 30, end: 960 }] });
      expect(press(/^Pick BEHIND,/)).toMatchObject({ kind: "layers", label: "BEHIND", layers: [{ id: "under-1", words: "BEHIND", start: 0, end: 60 }] });
      expect(refs(store)).toHaveLength(5);
      // By its row's icon, and by keyboard: the same thing, so not twice.
      act(() => store.getState().startPick());
      fireEvent.click(bar(/^Pick row of We are$/));
      expect(store.getState().lastPick?.outcome).toBe("duplicate");
      act(() => store.getState().startPick());
      fireEvent.keyDown(bar(/^Pick are,/), { key: "Enter" });
      expect(store.getState().lastPick?.outcome).toBe("duplicate");
      expect(store.getState().selectedLayerIds).toEqual([]);
      expect(screen.queryByRole("menu")).toBeNull();
    });

    it("says beside the pointer what a press would add", async () => {
      const { store } = await setup();
      act(() => store.getState().startPick());
      fireEvent.pointerMove(bar(/^Pick We are,/), { clientX: 200, clientY: 20 });
      expect(screen.getAllByRole("status").map((s) => s.textContent)).toContainEqual(expect.stringMatching(/^We are.+/));
    });
  });

  it("shows a word's values, its animation and its group, and a group's contents", async () => {
    const moving = { ...RAW[1]!, motion: { start: "1", duration: "1/3", opacity: { base: 0, tracks: [{ amount: 1, start: "0", duration: "1/10" }] }, depth: { base: -0.012, tracks: [{ amount: 0.012, start: "0", duration: "2/5" }] }, projection: { focal: 1000, vanish_x: 10, vanish_y: -999518 } } };
    const { store } = await setup(null, [RAW[0]!, moving, { ...RAW[2]!, scale: 0.5, motion: { ...moving.motion, ...RAW[2]!.motion, opacity: undefined } }, RAW[3]!]);
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^We, 2 layers/), { button: 0 });
    expect(screen.getByText("Text, 0:01.0 to 0:03.3")).toBeInTheDocument();
    fireEvent.click(bar(/^Transform Scale 50%$/));
    expect(screen.getByText("Scale").nextElementSibling).toHaveTextContent("%");
    expect(screen.getByLabelText("Scale in percent")).toHaveValue("50");
    fireEvent.click(bar(/^Animation 3 moves$/));
    expect(within(screen.getByRole("list", { name: "Animation" })).getAllByRole("listitem").map((i) => i.textContent)).toEqual(["Fades in0:01.00", "Moves up into place0:01.00", "Orange, then white0:01.33"]);
    fireEvent.click(screen.getByRole("button", { name: "We are" })); // the link to its group
    expect(store.getState().selectedLayerIds).toHaveLength(3);
    fireEvent.click(bar(/^Words/));
    fireEvent.click(bar(/^Transform Unchanged$/));
    expect(screen.getByLabelText("Scale in percent")).toHaveValue("100");
    fireEvent.click(bar(/^Words/));
    const inside = within(screen.getByRole("list", { name: "Words" }));
    expect(inside.getAllByRole("button").map((b) => b.textContent)).toEqual(["We0:01.00", "are0:01.50"]);
    expect(screen.getByLabelText("Position X in pixels")).toHaveValue("10");
    fireEvent.click(inside.getByRole("button", { name: /^are/ }));
    expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]);
  });

  it("shows a colour with keys as animated, and leaves it so when the words are changed", async () => {
    const lane = (...values: string[]) => ({ property: "color", keys: values.map((value, at) => ({ at: String(at), value })) });
    const text = (id: string, keyframes: object[]) => ({ id, kind: "text", text: id, color: "#ffffff", size_px: 80, x: 10, y: 20, start: "0", duration: "8", keyframes });
    const { store } = await setup(null, [text("Sale", [lane("#ff0000", "#0000ff")]), text("Many", [lane("#ff0000", "#ffff00", "#00a050", "#0000ff")]), text("Plain", [])]);
    const colour = () => screen.getByText("Colour").parentElement!;
    const select = (id: string) => act(() => store.getState().selectLayers([id]));
    select("Sale");
    expect(colour()).toHaveTextContent("Red, then blue");
    expect(screen.queryByLabelText("Pick a colour")).toBeNull();
    expect(screen.getByRole("img", { name: /^Colour has (a keyframe here|keyframes)$/ })).toBeInTheDocument();
    expect(screen.getByText("Its colour is animated. Ask the chat to change it.")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Words"), { target: { value: "Sold" } });
    await act(async () => void fireEvent.blur(screen.getByLabelText("Words")));
    expect(store.getState().project!.sequence.layers![0]).toMatchObject({ words: "Sold", colors: ["#ff0000", "#0000ff"], keys: { color: [0, 30] } });
    expect(colour()).toHaveTextContent("Red, then blue");
    select("Many");
    expect(colour()).toHaveTextContent("4 keyframes, red to blue");
    select("Plain");
    expect(screen.getByLabelText("Pick a colour")).toBeEnabled();
  });

  it("changes a word by hand in Properties, each change one undo", async () => {
    const { store } = await setup();
    const now = (key: string) => store.getState().project!.sequence.layers!.slice(1, 4).map((l) => (l as unknown as Record<string, unknown>)[key]);
    const type = async (label: string, value: string) => {
      fireEvent.change(screen.getByLabelText(label), { target: { value } });
      await act(async () => void fireEvent.blur(screen.getByLabelText(label)));
    };
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^We, 2 layers/), { button: 0 });
    fireEvent.pointerUp(window);
    await type("Words", "They");
    expect(now("words")).toEqual(["They", "They", "are"]);
    await type("Words", "  ");
    expect(screen.getByLabelText("Words")).toHaveValue("They");
    await type("Size in pixels", "90");
    expect(now("size")).toEqual([90, 90, 124]);
    await type("Colour", "00FF00");
    expect(now("color")).toEqual(["#ff6a4d", "#00ff00", "#ffffff"]);
    await type("Colour", "green");
    // What isn't a colour stays to be put right, with the reason.
    expect(screen.getByLabelText("Colour")).toHaveValue("green");
    expect(screen.getByRole("alert")).toHaveTextContent("six digits or letters from A to F");
    expect(now("color")[1]).toBe("#00ff00");
    fireEvent.keyDown(screen.getByLabelText("Colour"), { key: "Escape" });
    expect(screen.queryByRole("alert")).toBeNull();
    // The swatch: saved when the system's picker is left, not on its every move.
    const swatch = screen.getByLabelText<HTMLInputElement>("Pick a colour");
    fireEvent.input(swatch, { target: { value: "#0000ff" } });
    expect(now("color")[1]).toBe("#00ff00");
    await act(async () => void swatch.dispatchEvent(new Event("change", { bubbles: true })));
    expect(now("color")[1]).toBe("#0000ff");
    fireEvent.click(bar(/^Transform/));
    await type("Scale in percent", "150");
    await type("Opacity in percent", "250");
    expect([now("scale"), now("opacity")]).toEqual([[150, 150, undefined], [100, 100, 100]]);
    await pick("Reset transform");
    expect(now("scale")).toEqual([100, 100, undefined]);
    await act(() => store.getState().undo());
    expect(now("scale")).toEqual([150, 150, undefined]);
    fireEvent.click(bar(/^Time/));
    await act(async () => void fireEvent.click(bar(/^End \+1 frame$/)));
    expect(now("end")).toEqual([40, 101, 100]);
  });

  it("changes, and deletes, everything in a group as one undo", async () => {
    const { store } = await setup();
    const layers = () => store.getState().project!.sequence.layers!;
    fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
    fireEvent.change(screen.getByLabelText("Position X in pixels"), { target: { value: "110" } });
    await act(async () => void fireEvent.blur(screen.getByLabelText("Position X in pixels")));
    expect(layers().map((l) => l.x)).toEqual([0, 110, 110, 190, 0]);
    await pick("Delete group");
    expect(layers().map((l) => l.id)).toEqual(["shade-1", "under-1"]);
    expect(store.getState().selectedLayerIds).toEqual([]);
    await act(() => store.getState().undo());
    expect(layers().map((l) => l.x)).toEqual([0, 110, 110, 190, 0]);
  });

  it("holds a locked layer's values", async () => {
    await setup(null, RAW.map((l) => ({ ...l, locked: true })));
    fireEvent.pointerDown(bar(/^Shade, graphic/), { button: 0 });
    expect(screen.getByText("Locked, so nothing here can change.")).toBeInTheDocument();
    expect(screen.getByLabelText("Position X in pixels")).toBeDisabled();
    expect(more("Delete graphic")).toHaveAttribute("aria-disabled", "true");
  });

  it("moves what an animated group carries by hand in the picture, and says why it can't by number or in time", async () => {
    const { store } = await setup(null, RAW.map((l) => ({ ...l, group: "page/line" })), [{ group: "page", keyframes: [{ property: "scale", keys: [{ at: "0", value: 2 }] }] }]);
    const why = "It moves with its group. Ask the chat to change it.";
    const layers = () => JSON.stringify(store.getState().project!.sequence.layers);
    let before = layers();
    const pull = async (press: () => void) => {
      press();
      fireEvent.pointerMove(window, { clientX: 600, clientY: 150 });
      await act(async () => void fireEvent.pointerUp(window, { clientX: 600, clientY: 150 }));
    };
    // In the picture: at twice the size, half as far by the word's own numbers.
    click(500, 150);
    await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
    store.setState({ snapping: false });
    await vi.waitFor(() => expect(document.querySelector("[data-corner]")).toBeTruthy());
    expect(document.querySelector("[data-turn]")).toBeTruthy();
    const x = () => store.getState().project!.sequence.layers!.find((l) => l.id === "line-are-3")!.x;
    const was = x();
    await pull(() => click(500, 150));
    await vi.waitFor(() => expect(x()).toBeCloseTo(was + 50, 5));
    before = layers();
    fireEvent.click(bar(/^Transform/));
    for (const field of ["Position X in pixels", "Position Y in pixels", "Size in pixels", "Scale in percent"]) expect(screen.getByLabelText(field)).toBeDisabled();
    expect(screen.getByLabelText("Words")).toBeEnabled();
    expect(screen.getByLabelText("Colour")).toBeEnabled();
    // On the timeline: the line in the page. The page itself, whose keys they are, moves as one.
    await pull(() => fireEvent.pointerDown(bar(/^line, 5 layers/), { button: 0, clientX: 500 }));
    expect(JSON.stringify(store.getState().toast)).toContain(why);
    expect(layers()).toBe(before);
    const edit = vi.spyOn(store.getState().client, "applyEdit");
    await pull(() => fireEvent.pointerDown(bar(/^page, 5 layers/), { button: 0, clientX: 500 }));
    expect(edit.mock.calls.at(-1)![1]).toMatchObject({ type: "layers", group: "page", act: { do: "shift" } });
  });

  describe("a group the project has", () => {
    const PAGE = RAW.map((l) => (l.id.startsWith("line-") ? { ...l, group: l.id === "line-are-3" ? "page/end" : "page" } : l));

    it("shows when its own keys are, at its foot, as a title does", async () => {
      await setup(null, PAGE, [{ group: "page", keyframes: [{ property: "scale", keys: [{ at: "1", value: 1 }, { at: "3", value: 2 }] }, { property: "opacity", keys: [{ at: "3", value: 1 }] }] }] as unknown as EngineLayerGroup[]);
      const page = bar(/^page, 3 layers.*, animated$/);
      const keys = [...page.querySelectorAll<HTMLElement>("[data-group-key]")].map((k) => parseFloat(k.style.left));
      expect(keys).toHaveLength(2);
      // It begins at frame 30, as its first key; the other is at 90, of 30 to 100.
      expect(keys[0]).toBe(0);
      expect(keys[1]! / parseFloat(page.style.width)).toBeCloseTo(60 / 70, 1);
      expect(document.querySelectorAll("[data-group-key]")).toHaveLength(2);
    });

    it("is one row that opens in place", async () => {
      await setup(null, PAGE);
      expect(bar(/^page, 3 layers/)).toBeTruthy();
      expect(screen.queryByRole("button", { name: /^We, / })).toBeNull();
      await userEvent.click(screen.getByRole("button", { name: "Open page" }));
      expect(bar(/^We, 2 layers/)).toBeTruthy();
      expect(bar(/^end, text/)).toBeTruthy();
    });

    it("is hidden and locked as one, and a word in it says whose it is", async () => {
      const { store } = await setup(null, PAGE);
      const edit = vi.spyOn(store.getState().client, "applyEdit");
      await userEvent.click(screen.getByRole("button", { name: "Hide page" }));
      expect(edit.mock.calls.at(-1)![1]).toEqual({ type: "layerState", ids: [], groups: ["page"], patch: { hidden: true } });
      await vi.waitFor(() => expect(screen.getByRole("button", { name: "Show page" })).toBeTruthy());
      await userEvent.click(screen.getByRole("button", { name: "Open page" }));
      const word = screen.getByRole("button", { name: "Show We" });
      expect(word.title).toBe("Hidden with page. Show page to show it.");
      expect(word.getAttribute("aria-disabled")).toBe("true");
      const n = edit.mock.calls.length;
      await userEvent.click(word);
      expect(edit.mock.calls.length).toBe(n);
      await userEvent.click(screen.getByRole("button", { name: "Show page" }));
      await vi.waitFor(() => expect(screen.getByRole("button", { name: "Hide We" })).toBeTruthy());
    });
  });

  describe("by hand on the timeline", () => {
    /** From a press on an element to where it is let go, in px; `on` is looked at while it is held. */
    const drag = async (el: Element, by: number, on?: () => void, end: "up" | "Escape" = "up") => {
      fireEvent.pointerDown(el, { button: 0, clientX: 500 });
      fireEvent.pointerMove(window, { clientX: 500 + by });
      on?.();
      await act(async () => void (end === "up" ? fireEvent.pointerUp(window, { clientX: 500 + by }) : fireEvent.keyDown(window, { key: "Escape" })));
    };
    const edge = (name: RegExp, at: "start" | "end") => bar(name).querySelector(`[data-edge="${at}"]`)!;
    const ready = async () => {
      const it = await setup();
      it.store.setState({ snapping: false, zoom: 40 });
      fireEvent.click(await screen.findByRole("button", { name: "Open We are" }));
      const line = bar(/^We are, 3 layers/);
      const ppf = (parseFloat(line.style.width) + 2) / 70;
      const times = () => it.store.getState().project!.sequence.layers!.map((l) => [l.start, l.end]);
      const left = (name: RegExp) => Math.round(parseFloat(bar(name).style.left) / ppf);
      return { ...it, ppf, times, left };
    };

    it("moves a group with everything in it, following the hand, as one undo", async () => {
      const { store, ppf, times, left } = await ready();
      const before = times();
      await drag(bar(/^We are, 3 layers/), 10 * ppf, () => {
        expect([left(/^We are, 3/), left(/^We, 2/), left(/^are, text/)]).toEqual([40, 40, 55]);
        expect(times()).toEqual(before);
      });
      expect(times()).toEqual([[30, 960], [40, 50], [50, 110], [55, 110], [0, 60]]);
      expect(left(/^We are, 3/)).toBe(40);
      await act(() => store.getState().undo());
      expect(times()).toEqual(before);
      await drag(bar(/^We are, 3 layers/), 10 * ppf, undefined, "Escape");
      expect(times()).toEqual(before);
      expect(left(/^We are, 3/)).toBe(30);
    });

    it("leaves a group's own keys where they are while only one thing in it moves", async () => {
      const page = [RAW[1]!, RAW[2]!, RAW[3]!].map((l) => ({ ...l, group: "page" }));
      const { store } = await setup(null, page, [{ group: "page", keyframes: [{ property: "opacity", keys: [{ at: "1", value: 0 }, { at: "2", value: 1 }] }] }] as unknown as EngineLayerGroup[]);
      // As they are before what carries them has been worked out: then a hand can take one alone.
      act(() => store.setState((s) => ({ snapping: false, zoom: 40, project: { ...s.project!, sequence: { ...s.project!.sequence, layers: s.project!.sequence.layers!.map(({ carried: _, ...l }) => l) } } })));
      fireEvent.click(screen.getByRole("button", { name: "Open page" }));
      const keys = () => [...document.querySelectorAll<HTMLElement>("[data-group-key]")].map((k) => k.style.left);
      const before = keys();
      expect(before).toHaveLength(2);
      const one = bar(/^are, text/);
      const was = one.style.left;
      await drag(one, 60, () => {
        expect(bar(/^are, text/).style.left).not.toBe(was);
        expect(keys()).toEqual(before);
      }, "Escape");
      // All of it moved, they go along: at the same place in its bar.
      const all = bar(/^page, 3 layers/);
      const from = all.style.left;
      await drag(all, 60, () => {
        expect(bar(/^page, 3 layers/).style.left).not.toBe(from);
        expect(keys()).toEqual(before);
      }, "Escape");
    });

    it("trims by an edge, a click only selects, and the razor leaves it", async () => {
      const { store, ppf, times } = await ready();
      await drag(edge(/^are, text/, "end"), -20 * ppf);
      expect(times()[3]).toEqual([45, 80]);
      await drag(edge(/^We are, 3 layers/, "end"), 5 * ppf);
      expect(times().slice(1, 4)).toEqual([[30, 40], [40, 105], [45, 80]]);
      const now = times();
      await drag(bar(/^are, text/), 1);
      act(() => store.getState().setTool("razor"));
      await drag(bar(/^are, text/), 10 * ppf);
      expect(times()).toEqual(now);
    });

    it("snaps to another layer's edge", async () => {
      const { store, ppf, times } = await ready();
      store.setState({ snapping: true, frame: 900 });
      // 'are' comes on a little after 'We' settles at 40.
      await drag(edge(/^are, text/, "start"), -5 * ppf + 1, () => expect(document.querySelector("[class*=snapLine]")).not.toBeNull());
      expect(times()[3]).toEqual([40, 100]);
      expect(document.querySelector("[class*=snapLine]")).toBeNull();
    });

    it("deletes what is selected with the Delete key, and moves it by a frame with Alt and an arrow", async () => {
      const { store, times } = await ready();
      fireEvent.pointerDown(bar(/^are, text/), { button: 0 });
      await act(async () => void fireEvent.keyDown(document.body, { key: "ArrowRight", altKey: true }));
      expect(times()[3]).toEqual([46, 101]);
      await act(async () => void fireEvent.keyDown(document.body, { key: "Delete" }));
      expect(store.getState().project!.sequence.layers!.map((l) => l.id)).not.toContain("line-are-3");
    });
  });

  describe("by hand in the picture", () => {
    const shown = () => document.querySelector<HTMLElement>("[data-layer-box]")!;
    const at = () => [shown().style.left, shown().style.top, shown().style.width].map((v) => Math.round((parseFloat(v) / 100) * (v === shown().style.top ? 1080 : 1920)));
    const layer = (store: Awaited<ReturnType<typeof setup>>["store"], id: string) => store.getState().project!.sequence.layers!.find((l) => l.id === id)!;
    const pressed = async () => {
      const it = await setup();
      click(500, 150);
      await vi.waitFor(() => expect(shown()).toHaveAttribute("data-editable"));
      return it;
    };

    it("moves what is selected with the hand, and asks where it is once let go", async () => {
      const { store, layerBox } = await pressed();
      layerBox.mockClear();
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 550, clientY: 130 });
      expect(at()).toEqual([450, 80, 200]);
      expect(layer(store, "line-are-3").x).toBe(90);
      expect(layerBox).not.toHaveBeenCalled();
      BOXES["line-are-3"] = { x0: 450, y0: 80, x1: 650, y1: 180 };
      await act(async () => void fireEvent.pointerUp(window));
      await vi.waitFor(() => expect(layerBox).toHaveBeenCalled());
      expect([layer(store, "line-are-3").x, layer(store, "line-are-3").y]).toEqual([140, 0]);
      expect(at()).toEqual([450, 80, 200]);
      BOXES["line-are-3"] = { x0: 400, y0: 100, x1: 600, y1: 200 };
    });

    it("resizes by a corner about the opposite one, and Escape puts it back", async () => {
      const { store } = await pressed();
      const corner = (c: string) => document.querySelector(`[data-corner="${c}"]`)!;
      fireEvent.pointerDown(corner("se"), { button: 0, clientX: 600, clientY: 200 });
      fireEvent.pointerMove(window, { clientX: 700, clientY: 250 });
      expect(at()).toEqual([400, 100, 300]);
      fireEvent.keyDown(window, { key: "Escape" });
      expect(at()).toEqual([400, 100, 200]);
      fireEvent.pointerDown(corner("nw"), { button: 0, clientX: 400, clientY: 100 });
      fireEvent.pointerMove(window, { clientX: 500, clientY: 150 });
      await act(async () => void fireEvent.pointerUp(window));
      const are = layer(store, "line-are-3");
      expect([are.size, are.x, are.y]).toEqual([62, 345, 110]);
    });

    it("builds a second quick drag on the first, and on what an agent did meanwhile", async () => {
      const { store, client } = await pressed();
      const real = client.applyEdit.bind(client);
      const gates: (() => void)[] = [];
      client.applyEdit = async (...a) => (await new Promise<void>((f) => gates.push(f)), real(...a));
      const pull = (dx: number) => {
        const x = at()[0]! + 50;
        click(x, 150);
        fireEvent.pointerMove(window, { clientX: x + dx, clientY: 150 });
        fireEvent.pointerUp(window);
      };
      pull(30);
      expect(at()[0]).toBe(430);
      pull(20);
      expect(at()[0]).toBe(450);
      for (let i = 0; i < 2; i++) {
        await vi.waitFor(() => expect(gates.length).toBe(i + 1));
        await act(async () => gates[i]!());
      }
      await vi.waitFor(() => expect(layer(store, "line-are-3").x).toBe(140));
    });

    it("lines up with the frame and other things while it is dragged, and shows on what", async () => {
      const { store } = await pressed();
      const lines = () => [...document.querySelectorAll("[data-guide]")].map((l) => l.getAttribute("data-guide"));
      store.setState({ snapping: true });
      // Its middle, at 500, comes within 4 px of the frame's, at 960.
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 956, clientY: 160 });
      expect(at()).toEqual([860, 110, 200]);
      expect(lines()).toEqual(["x"]);
      fireEvent.pointerMove(window, { clientX: 900, clientY: 160 });
      expect([at()[0], lines()]).toEqual([800, []]);
      fireEvent.pointerMove(window, { clientX: 956, clientY: 160 });
      await act(async () => void fireEvent.pointerUp(window));
      expect(lines()).toEqual([]);
      expect(layer(store, "line-are-3").x).toBe(90 + 460);
    });

    it("turns by the handle above it, and stops upright", async () => {
      const { store } = await pressed();
      const turn = () => document.querySelector("[data-turn]")!;
      const pull = async (x: number, y: number, shiftKey = false) => {
        fireEvent.pointerDown(turn(), { button: 0, clientX: 500, clientY: 80 });
        fireEvent.pointerMove(window, { clientX: x, clientY: y, shiftKey });
        await act(async () => void fireEvent.pointerUp(window));
      };
      // The box's middle is 500, 150: to its right is a quarter turn.
      await pull(700, 152);
      expect(layer(store, "line-are-3").turn).toBe(90);
      fireEvent.click(bar(/^Transform Turned 90°$/));
      expect(screen.getByLabelText("Rotation in degrees")).toHaveValue("90");
      // Past half a turn it is the same angle the other way round, not one cut off at 180.
      fireEvent.change(screen.getByLabelText("Rotation in degrees"), { target: { value: "270" } });
      await act(async () => void fireEvent.blur(screen.getByLabelText("Rotation in degrees")));
      expect(layer(store, "line-are-3").turn).toBe(-90);
      await pick("Reset transform");
      expect(layer(store, "line-are-3").turn ?? 0).toBe(0);
      expect(more("Reset transform")).toHaveAttribute("aria-disabled", "true");
    });

    it("types over a text pressed twice, and keeps it there when it can't be saved", async () => {
      const { store, client } = await pressed();
      const user = userEvent.setup({ delay: null });
      const field = () => screen.queryByLabelText("Words in the picture");
      const twice = async () => {
        for (let i = 0; i < 2; i++) {
          click(500, 150);
          fireEvent.pointerUp(window);
        }
        await vi.waitFor(() => expect(field()).toHaveFocus());
      };
      await twice();
      await user.keyboard("were{Enter}");
      await vi.waitFor(() => expect(field()).toBeNull());
      expect(layer(store, "line-are-3").words).toBe("were");
      await vi.waitFor(() => expect(shown()).toBeTruthy());
      await twice();
      await user.keyboard("not{Escape}");
      expect(field()).toBeNull();
      expect(layer(store, "line-are-3").words).toBe("were");
      await twice();
      client.applyEdit = () => Promise.reject(Object.assign(new Error("no"), { code: "no_space" }));
      await user.keyboard("lost{Enter}");
      await vi.waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("There isn’t enough free space"));
      expect(field()).toHaveValue("lost");
    });

    it("types a second line, and shows each as large as one line of the box", async () => {
      const { store } = await pressed();
      const user = userEvent.setup({ delay: null });
      const field = () => screen.queryByLabelText("Words in the picture") as HTMLTextAreaElement | null;
      const twice = async () => {
        for (let i = 0; i < 2; i++) (click(500, 150), fireEvent.pointerUp(window));
        await vi.waitFor(() => expect(field()).toHaveFocus());
        return parseFloat(field()!.style.fontSize);
      };
      const one = await twice();
      await user.keyboard("we{Shift>}{Enter}{/Shift}are{Enter}");
      await vi.waitFor(() => expect(layer(store, "line-are-3").words).toBe("we\nare"));
      await vi.waitFor(() => expect(shown()).toBeTruthy());
      // The box here stays as large as it was.
      expect(await twice()).toBeCloseTo(one / 2);
    });

    it("closes the words typed over when they are cleared, and on another frame, where they don't come back", async () => {
      const { store } = await pressed();
      const user = userEvent.setup({ delay: null });
      const field = () => screen.queryByLabelText("Words in the picture");
      const twice = async () => {
        for (let i = 0; i < 2; i++) (click(500, 150), fireEvent.pointerUp(window));
        await vi.waitFor(() => expect(field()).toHaveFocus());
      };
      await twice();
      await user.clear(field()!);
      await user.tab();
      await vi.waitFor(() => expect(field()).toBeNull());
      expect(layer(store, "line-are-3").words).toBe("are");
      await vi.waitFor(() => expect(shown()).toBeTruthy());
      await twice();
      await user.keyboard("were");
      // The end of the film's words: nothing is on screen there.
      act(() => store.setState({ frame: 5000 }));
      act(() => store.setState({ frame: 60 }));
      expect(field()).toBeNull();
      await vi.waitFor(() => expect(layer(store, "line-are-3").words).toBe("were"));
    });

    it("resizes about the right corner though the move before it isn't saved yet", async () => {
      const { store, client } = await pressed();
      const real = client.applyEdit.bind(client);
      let go = () => {};
      const gate = new Promise<void>((f) => (go = f));
      client.applyEdit = async (...a) => (await gate, real(...a));
      // Its box is at 400, 100, and its own place at 90, 20.
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 700, clientY: 150 });
      fireEvent.pointerUp(window);
      fireEvent.pointerDown(document.querySelector('[data-corner="se"]')!, { button: 0, clientX: 800, clientY: 200 });
      fireEvent.pointerMove(window, { clientX: 1000, clientY: 300 });
      fireEvent.pointerUp(window);
      await act(async () => go());
      // Moved by 200 to 290; then twice as big about the box's corner at 600, 100.
      await vi.waitFor(() => expect(layer(store, "line-are-3").size).toBe(248));
      expect([layer(store, "line-are-3").x, layer(store, "line-are-3").y]).toEqual([600 + (290 - 600) * 2, 100 + (20 - 100) * 2]);
    });

    it("has no corners to pull until all of it is measured", async () => {
      const it = await setup();
      let answer = () => {};
      const held = new Promise<void>((f) => (answer = f));
      it.layerBox.mockImplementation(async (_p, id) => (id === "line-we-2" && (await held), BOXES[id] ?? null));
      act(() => it.store.setState({ frame: 61 }));
      fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
      fireEvent.pointerUp(window);
      await vi.waitFor(() => expect(shown()).toBeTruthy());
      expect(document.querySelector("[data-corner]")).toBeNull();
      await act(async () => answer());
      await vi.waitFor(() => expect(document.querySelectorAll("[data-corner]")).toHaveLength(4));
    });

    it("carries the picture with the hand until the engine has drawn it anew, and only the box where it can't", async () => {
      const it = await setup();
      const region = { x: 410, y: 110, width: 180, height: 80 };
      const frameParts = vi.fn(async (_p: string, _ids: string[], _f: number) => ({ rest: "rest.png", runs: [{ url: "are.png", region, moves: true }, { url: "over.png", region, moves: false }] }));
      Object.assign(it.client, { frameParts });
      click(500, 150);
      await vi.waitFor(() => expect(shown()).toHaveAttribute("data-editable"));
      const carried = () => document.querySelector<HTMLElement>("[data-carried-layers]");
      const place = () => [carried()!.style.left, carried()!.style.top, carried()!.style.width].map((v, i) => Math.round((parseFloat(v) / 100) * (i === 1 ? 1080 : 1920)));
      // Quicker than the parts: the box alone.
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 520, clientY: 150 });
      expect(carried()).toBeNull();
      fireEvent.keyDown(window, { key: "Escape" });
      await vi.waitFor(() => expect(frameParts).toHaveBeenCalledWith("p-walkthrough", ["line-are-3"], 60, expect.anything()));
      await act(async () => void (await new Promise((f) => setTimeout(f, 20))));
      expect(frameParts).toHaveBeenCalledTimes(1);
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 550, clientY: 130 });
      expect(place()).toEqual([460, 90, 180]);
      fireEvent.keyDown(window, { key: "Escape" });
      expect(carried()).toBeNull();
      // Twice as big about the opposite corner, which is where the box began.
      fireEvent.pointerDown(document.querySelector('[data-corner="se"]')!, { button: 0, clientX: 600, clientY: 200 });
      fireEvent.pointerMove(window, { clientX: 800, clientY: 300 });
      expect(place()).toEqual([420, 120, 360]);
      it.drawn(false);
      await act(async () => void fireEvent.pointerUp(window));
      await vi.waitFor(() => expect(layer(it.store, "line-are-3").size).toBe(248));
      expect(place()).toEqual([420, 120, 360]);
      it.drawn(true);
      expect(carried()).toBeNull();
    });

    it("moves only the box of what is dragged right after another thing, not the other's picture", async () => {
      const it = await setup();
      const frameParts = vi.fn(async (_p: string, ids: string[]) => ({ rest: "rest.png", runs: [{ url: `${ids.join()}.png`, region: { x: 0, y: 0, width: 10, height: 10 }, moves: true }] }));
      Object.assign(it.client, { frameParts });
      const carried = () => document.querySelector<HTMLElement>("[data-carried-layers]");
      click(500, 150);
      await vi.waitFor(() => expect(frameParts).toHaveBeenCalledTimes(1));
      await act(async () => void (await new Promise((f) => setTimeout(f, 20))));
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 550, clientY: 150 });
      it.drawn(false);
      await act(async () => void fireEvent.pointerUp(window));
      expect(carried()).toHaveAttribute("src", "line-are-3.png");
      const left = carried()!.style.left;
      // Another word, before the engine has drawn the first where it is now.
      click(200, 150);
      await vi.waitFor(() => expect(it.store.getState().selectedLayerIds).not.toContain("line-are-3"));
      await vi.waitFor(() => expect(shown()).toHaveAttribute("data-editable"));
      click(200, 150);
      fireEvent.pointerMove(window, { clientX: 300, clientY: 250 });
      expect(carried()).toHaveAttribute("src", "line-are-3.png");
      expect(carried()!.style.left).toBe(left);
    });

    it("saves a drag in no other project than the one it began in", async () => {
      const { store, client } = await setup();
      const edits = vi.spyOn(client, "applyEdit");
      click(500, 150);
      await vi.waitFor(() => expect(shown()).toHaveAttribute("data-editable"));
      click(500, 150);
      fireEvent.pointerMove(window, { clientX: 550, clientY: 130 });
      const other = { ...store.getState().project!, id: "p-other" };
      act(() => store.setState({ project: other }));
      await act(async () => void fireEvent.pointerUp(window));
      // A bar on the timeline as well.
      act(() => store.setState({ project: { ...other, id: "p-walkthrough" } }));
      fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0, clientX: 300 });
      fireEvent.pointerMove(window, { clientX: 360 });
      act(() => store.setState({ project: other }));
      await act(async () => void fireEvent.pointerUp(window));
      expect(edits).not.toHaveBeenCalled();
      expect(store.getState().project!.sequence.layers).toBe(other.sequence.layers);
    });

    it("still selects what is clicked inside the box, and holds a locked layer", async () => {
      const { store } = await setup();
      fireEvent.pointerDown(bar(/^We are, 3 layers/), { button: 0 });
      await vi.waitFor(() => expect(shown()).toHaveAttribute("data-editable"));
      await vi.waitFor(() => expect(at()[2]).toBe(500));
      click(500, 150);
      await act(async () => void fireEvent.pointerUp(window));
      await vi.waitFor(() => expect(store.getState().selectedLayerIds).toEqual(["line-are-3"]));
      await act(async () => void (await store.getState().edit({ type: "layerState", ids: ["line-are-3"], patch: { locked: true } }, "Locked")));
      await vi.waitFor(() => expect(shown()).not.toHaveAttribute("data-editable"));
      expect(document.querySelector("[data-corner]")).toBeNull();
    });
  });

  describe("what is typed", () => {
    const user = userEvent.setup({ delay: null });
    const layers = (store: Awaited<ReturnType<typeof setup>>["store"]) => store.getState().project!.sequence.layers!;
    const settles = () => act(async () => void (await new Promise((f) => setTimeout(f, 0))));
    const press = async (name: RegExp) => {
      await user.pointer([{ keys: "[MouseLeft>]", target: bar(name) }, { keys: "[/MouseLeft]" }]);
      await settles();
    };
    const type = async (label: string, text: string) => {
      await user.clear(screen.getByLabelText(label));
      await user.type(screen.getByLabelText(label), text);
    };
    const opened = async () => {
      const it = await setup();
      await user.click(screen.getByRole("button", { name: "Open We are" }));
      return it;
    };

    it("is saved to the word it was typed for when something else is pressed", async () => {
      const { store } = await opened();
      await press(/^We, 2 layers/);
      await type("Words", "They");
      await press(/^are, text/);
      expect(layers(store).map((l) => l.words)).toEqual([undefined, "They", "They", "are", "BEHIND"]);
      expect(screen.getByLabelText("Words")).toHaveValue("are");
      // A number too, and by a press on nothing or on a clip.
      await type("Position X in pixels", "500");
      act(() => store.getState().selectClips(["c-street"]));
      await settles();
      expect(layers(store).map((l) => l.x)).toEqual([0, 10, 10, 500, 0]);
    });

    it("saves a colour from the swatch to its word when something else is pressed before the picker closes", async () => {
      const { store } = await opened();
      await press(/^We, 2 layers/);
      fireEvent.input(screen.getByLabelText("Pick a colour"), { target: { value: "#0000ff" } });
      await press(/^are, text/);
      expect(layers(store).map((l) => l.color)).toEqual([undefined, "#ff6a4d", "#0000ff", "#ffffff", undefined]);
    });

    it("typed for a word never goes to its group, though both begin with the same layer", async () => {
      const { store } = await opened();
      await press(/^We, 2 layers/);
      await type("Position X in pixels", "500");
      await press(/^We are, 3 layers|^They are/);
      expect(layers(store).map((l) => l.x)).toEqual([0, 500, 500, 90, 0]);
      expect(screen.getByLabelText("Position X in pixels")).toHaveValue("90");
    });

    it("is said, with what happened, when its word is gone or its save is refused", async () => {
      const { store, agent, client } = await opened();
      await press(/^are, text/);
      await type("Words", "were");
      await agent(RAW.filter((l) => l.id !== "line-are-3"));
      await settles();
      expect(store.getState().toast).toMatchObject({ text: "“were” wasn’t saved. It isn’t in the project any more.", keep: true });

      await press(/^We, |^We$|^We are/);
      await type("Words", "They");
      client.applyEdit = () => Promise.reject(Object.assign(new Error("no space"), { code: "no_space" }));
      await user.tab();
      await settles();
      expect(screen.getByLabelText("Words")).toHaveValue("They");
      expect(screen.getByRole("alert")).toHaveTextContent("There isn’t enough free space on the disk.");
    });
  });

  it("marks what has keyframes, and only that", async () => {
    const keys = (...at: string[]) => at.map((t, i) => ({ at: t, value: { x: i, y: 0 } }));
    const { store } = await setup(null, [RAW[0]!, RAW[1]!, RAW[2]!, { id: "line-are-3", kind: "text", text: "are", x: 90, y: 20, start: "3/2", duration: "2", keyframes: [{ property: "position", keys: keys("0", "1/2") }] }]);
    fireEvent.click(screen.getByRole("button", { name: "Open We are" }));
    fireEvent.pointerDown(bar(/^are, text/), { button: 0 });
    expect(screen.getByRole("img", { name: "Position has a keyframe here" })).toHaveAttribute("data-state", "on");
    act(() => store.setState({ frame: 61 }));
    expect(screen.getByRole("img", { name: "Position has keyframes" })).toHaveAttribute("data-state", "animated");
    fireEvent.click(bar(/^Transform/));
    expect(screen.getByLabelText("Scale in percent")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: /^Scale has/ })).toBeNull();
  });
});

describe("words that arrive one by one", () => {
  const LINE = [{ id: "l", kind: "text", text: "one two three", size_px: 90, x: 10, y: 20, opacity: 1, start: "1", duration: "4", word_times: ["0", "1", "2"] }];
  const marks = () => [...document.querySelectorAll<HTMLElement>("[data-word]")];

  it("stand where they arrive, and one is dragged between its neighbours as one edit", async () => {
    const { store } = await setup(null, LINE);
    const words = () => [...document.querySelectorAll('[data-layer-bar] [class*="word"]')].map((w) => w.textContent);
    expect(words()).toEqual(["one", "two", "three"]);
    const [, two, three] = marks().map((m) => parseFloat(m.style.left));
    const perFrame = (three! - two!) / 30;
    fireEvent.pointerDown(marks()[1]!, { button: 0, clientX: 100 });
    fireEvent.pointerMove(window, { clientX: 100 + 10 * perFrame });
    expect(screen.getByRole("status")).toHaveTextContent("“two” 0:02.10+10 frames");
    expect(store.getState().project!.sequence.layers![0]!.start).toBe(30);
    fireEvent.pointerMove(window, { clientX: 100 + 500 * perFrame });
    expect(screen.getByRole("status")).toHaveTextContent("“two” 0:03.00");
    fireEvent.pointerMove(window, { clientX: 100 + 6 * perFrame });
    await act(async () => void fireEvent.pointerUp(window));
    expect(store.getState().project!.sequence.layers![0]).toMatchObject({ start: 30, end: 150, arrives: [0, 36, 60] });
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence.layers![0]!.arrives).toEqual([0, 30, 60]);
  });

  it("stay where they are with Escape, when locked, and on a bar too narrow for them", async () => {
    const { store } = await setup(null, [{ ...LINE[0]!, locked: true }]);
    const drag = () => {
      fireEvent.pointerDown(marks()[1]!, { button: 0, clientX: 100 });
      fireEvent.pointerMove(window, { clientX: 160 });
    };
    drag();
    expect(screen.queryByRole("status")).toBeNull();
    act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, layers: s.project!.sequence.layers!.map(({ locked: _, ...l }) => l) } } })));
    drag();
    expect(screen.getByRole("status")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("status")).toBeNull();
    expect(store.getState().project!.sequence.layers![0]!.arrives).toEqual([0, 30, 60]);
    act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, layers: s.project!.sequence.layers!.map((l) => ({ ...l, end: l.start + 5, arrives: [0, 1, 2] })) } } })));
    expect(marks()).toHaveLength(0);
  });
});

it("shows a 3D scene, an effect and a kind it doesn't know, each to select, hide and delete, with nothing empty in Properties", async () => {
  const { store } = await setup(null, [
    { id: "product", kind: "scene", start: "1", duration: "4", scene: { parts: { cup: { shape: "cylinder" } } }, start_on: { moment: "boom" } },
    { id: "burst", kind: "vector", x: 0, y: 0, scale: 1, opacity: 1, start: "6", duration: "2", effects: [{ id: "burst", effect: "sparks" }] },
    { id: "curve", kind: "plot", start: "9", duration: "2" },
  ]);
  const press = (name: RegExp) => fireEvent.click(screen.getByRole("button", { name }));
  const pick = (name: RegExp) => fireEvent.keyDown(screen.getByRole("button", { name }), { key: "Enter" });

  pick(/^Product, 3D scene, .*tied to boom/);
  expect(screen.getByText(/^3D scene, /)).toBeInTheDocument();
  expect(screen.getByText("Cup")).toBeInTheDocument();
  expect(screen.getByText(/fills the picture/)).toBeInTheDocument();
  expect(screen.queryByText("Position")).toBeNull();
  expect(screen.getByRole("slider", { name: "Opacity" })).toBeEnabled();

  pick(/^Burst, effect, /);
  expect(screen.getByText(/^Effect, /)).toBeInTheDocument();
  expect(screen.getByRole("textbox", { name: /Position X/ })).toBeEnabled();

  pick(/^Curve, plot, /);
  expect(screen.getByText(/^Plot, /)).toBeInTheDocument();
  press(/^Hide Curve/);
  await vi.waitFor(() => expect(store.getState().project!.sequence.layers!.find((l) => l.id === "curve")!.hidden).toBe(true));
  await act(async () => void (await store.getState().edit({ type: "removeLayers", ids: ["curve"] }, "Deleted", "Delete")));
  expect(screen.queryByRole("button", { name: /^Curve, / })).toBeNull();
});

it("puts moments on the ruler, says when one is lost, and goes to one on a press", async () => {
  const { store } = await setup(null, [{ id: "price", kind: "text", text: "Today", x: 0, y: 0, start: "2", duration: "2", start_on: { moment: "sale" } }]);
  const moments = [{ id: "boom", at: 30, follows: "the word “go”" }, { id: "sale", at: 90, follows: "the word “today”", lost: true as const }];
  await act(async () => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, moments } } })));
  const mark = (id: string) => document.querySelector<HTMLElement>(`[data-moment="${id}"]`)!;
  expect(mark("boom").dataset.lost).toBeUndefined();
  expect(mark("sale").title).toMatch(/has lost the word “today”/);
  expect(document.querySelector('[data-tie="sale"]')).toHaveAttribute("data-lost");
  fireEvent.keyDown(screen.getByRole("button", { name: /^Today, text/ }), { key: "Enter" });
  expect(screen.getByText(/has lost the word “today”/, { selector: "p" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: /^Today, text/ })).toHaveAccessibleName(/tied to sale, which is lost/);
  expect(within(screen.getByRole("list", { name: "Moments" })).getAllByRole("listitem")).toHaveLength(2);
  fireEvent.pointerDown(mark("boom"), { button: 0, clientX: 300 });
  expect(store.getState().frame).toBe(30);
  // A hand that trembles stays there; a drag goes on.
  fireEvent.pointerMove(window, { clientX: 301 });
  expect(store.getState().frame).toBe(30);
  fireEvent.pointerMove(window, { clientX: 400 });
  expect(store.getState().frame).not.toBe(30);
  fireEvent.pointerUp(window);
});

it("moves a moment that follows nothing by hand, with what starts on it, and none that follows a word", async () => {
  const { store } = await setup(null, [{ id: "price", kind: "text", text: "Today", x: 0, y: 0, start: "1", duration: "2", start_on: { moment: "boom" } }]);
  const moments = [{ id: "boom", at: 30 }, { id: "sale", at: 90, follows: "the word “today”" }];
  await act(async () => store.setState((s) => ({ snapping: false, project: { ...s.project!, sequence: { ...s.project!.sequence, moments } } })));
  const mark = (id: string) => document.querySelector<HTMLElement>(`[data-moment="${id}"]`)!;
  const left = () => parseFloat(screen.getByRole("button", { name: /^Today, text/ }).style.left);
  const was = { mark: parseFloat(mark("boom").style.left), bar: left(), frame: store.getState().frame };
  const edit = vi.spyOn(store.getState(), "edit").mockResolvedValue(true);
  // Let go of with Esc it is where it was.
  fireEvent.pointerDown(mark("boom"), { button: 0, clientX: 300 });
  fireEvent.pointerMove(window, { clientX: 500 });
  const by = parseFloat(mark("boom").style.left) - was.mark;
  expect(by).toBeGreaterThan(100);
  expect(left() - was.bar).toBeCloseTo(by, 3);
  expect(store.getState().frame).toBe(was.frame);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(parseFloat(mark("boom").style.left)).toBe(was.mark);
  expect(edit).not.toHaveBeenCalled();

  fireEvent.pointerDown(mark("boom"), { button: 0, clientX: 300 });
  fireEvent.pointerMove(window, { clientX: 500 });
  await act(async () => void fireEvent.pointerUp(window));
  expect(edit.mock.calls).toEqual([[{ type: "moveMoments", ids: ["boom"], at: expect.any(Number) }, expect.stringMatching(/^Moved boom .* later$/), "Move boom", "p-walkthrough"]]);
  // Until it is saved a second grab does nothing: the project has it elsewhere still.
  let saved = (_: boolean) => {};
  edit.mockReturnValueOnce(new Promise((r) => (saved = r)));
  const drag = () => {
    fireEvent.pointerDown(mark("boom"), { button: 0, clientX: 300 });
    fireEvent.pointerMove(window, { clientX: 500 });
    fireEvent.pointerUp(window);
  };
  drag();
  drag();
  expect(edit).toHaveBeenCalledTimes(2);
  expect(store.getState().frame).toBe(was.frame);
  await act(async () => saved(true));
  // A press goes to it, and one that follows a word stays with that.
  fireEvent.pointerDown(mark("boom"), { button: 0, clientX: 300 });
  fireEvent.pointerUp(window);
  expect(store.getState().frame).toBe(30);
  fireEvent.pointerDown(mark("sale"), { button: 0, clientX: 300 });
  fireEvent.pointerMove(window, { clientX: 500 });
  fireEvent.pointerUp(window);
  expect(edit).toHaveBeenCalledTimes(2);
});

it("takes only the end along with a moment that a layer ends on, and says so", async () => {
  const { store } = await setup(null, [{ id: "price", kind: "text", text: "Today", x: 0, y: 0, start: "1", duration: "2", end_on: { moment: "boom", offset: "1/2" } }]);
  await act(async () => store.setState((s) => ({ snapping: false, project: { ...s.project!, sequence: { ...s.project!.sequence, moments: [{ id: "boom", at: 75 }] } } })));
  const bar = () => screen.getByRole("button", { name: /^Today, text/ });
  const box = () => [parseFloat(bar().style.left), parseFloat(bar().style.width)] as const;
  expect(bar()).toHaveAccessibleName(/tied to boom/);
  expect(bar().querySelectorAll("[data-tie-end]")).toHaveLength(1);
  const was = box();
  fireEvent.pointerDown(document.querySelector('[data-moment="boom"]')!, { button: 0, clientX: 300 });
  fireEvent.pointerMove(window, { clientX: 400 });
  expect(box()[0]).toBe(was[0]);
  expect(box()[1]).toBeGreaterThan(was[1] + 50);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(box()).toEqual(was);
  fireEvent.keyDown(bar(), { key: "Enter" });
  if (!screen.queryByText("Ends on")) fireEvent.click(screen.getByRole("button", { name: /^Time/ }));
  expect(screen.getByText("Ends on").parentElement).toHaveTextContent(/boom, 0\.50? s after$/);
  // Before its start it can't end there.
  await act(async () => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, moments: [{ id: "boom", at: 10 }] } } })));
  expect(screen.getByText("Ends on").parentElement).toHaveTextContent(/boom, 0\.50? s after, now before its start$/);
  expect(screen.queryByText("Starts on")).toBeNull();
});

it("says which clip a label sticks to, and selects it", async () => {
  const label = { id: "label", kind: "text", text: "Here", x: 0, y: 0, start: "1", duration: "2" };
  const { store, agent } = await setup(null, [label]);
  const clip = store.getState().project!.sequence.clips[0]!;
  await agent([{ ...label, follow: { clip: clip.id, x: 10, y: 10, at: "1" } }]);
  fireEvent.keyDown(screen.getByRole("button", { name: /^Here, text/ }), { key: "Enter" });
  const row = screen.getByText("Follows").parentElement!;
  fireEvent.click(within(row).getByRole("button"));
  expect(store.getState().selectedClipIds).toContain(clip.id);
  // Gone from the film, there is nothing to name: its keys are its own.
  await agent([{ ...label, follow: { clip: "gone", x: 10, y: 10, at: "1" } }]);
  fireEvent.keyDown(screen.getByRole("button", { name: /^Here, text/ }), { key: "Enter" });
  expect(screen.queryByText("Follows")).toBeNull();
});

it("says which clip a group sticks to", async () => {
  const word = (id: string, text: string, x: number) => ({ id, kind: "text", text, x, y: 0, start: "1", duration: "2", group: "Sign" });
  const clip = new FixtureClient();
  const first = (clip as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!.sequence.clips[0]!.id;
  const { store } = await setup(null, [word("a", "Open", 0), word("b", "today", 90)], [{ group: "Sign", follow: { clip: first } }]);
  fireEvent.keyDown(screen.getByRole("button", { name: /^Sign, 2 layers/ }), { key: "Enter" });
  fireEvent.click(within(screen.getByText("Follows").parentElement!).getByRole("button"));
  expect(store.getState().selectedClipIds).toContain(first);
});

it("says of a file in Media that a 3D scene shows it, and selects that scene", async () => {
  const { store, agent } = await setup(null, []);
  const { id } = store.getState().project!.media.find((m) => !store.getState().project!.sequence.clips.some((c) => c.assetId === m.id))!;
  act(() => store.getState().selectAsset(id));
  expect(screen.getByText("Not yet")).toBeInTheDocument();
  await agent([{ kind: "scene", id: "advert", start: "1", duration: "2", scene: { parts: { screen: { shape: "box", video: { media: id } } } } }]);
  act(() => store.getState().selectAsset(id));
  expect(screen.queryByText("Not yet")).toBeNull();
  fireEvent.click(within(screen.getByRole("list", { name: "On the timeline" })).getByRole("button", { name: /Advert/ }));
  expect(store.getState().selectedLayerIds).toEqual(["advert"]);
});

it("says of a graph where it lies, and nothing where it has no one place", async () => {
  const of = { x: 0, y: 0, start: "1", duration: "4", group: "wave" };
  const raw = [{ id: "wave-axes", kind: "vector", svg: "f", ...of }, { id: "wave-curve", kind: "vector", svg: "f", ...of }, { id: "wave-formula", kind: "text", text: "y = x", ...of, x: 700, y: 90 }];
  const { store } = await setup(null, raw, [{ group: "wave" }]);
  const listed = { group: "wave", axes: "wave-axes", curves: ["wave-curve"], formulas: ["wave-formula"] };
  const show = (frame?: { x: number; y: number }) => act(async () => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, layers: layersOf(raw, FPS, 960, s.project!.sequence.layerGroups, [{ ...listed, ...(frame ? { frame } : {}) }]) } } })));
  await show({ x: 268.8, y: 259.2 });
  act(() => store.getState().selectLayers(raw.map((l) => l.id), "stored:wave"));
  expect(screen.getByText(/^Graph, 0:01/)).toBeInTheDocument();
  expect(screen.getByRole("textbox", { name: /^Position X/ })).toHaveValue("269");
  expect(screen.getByRole("textbox", { name: /^Position Y/ })).toHaveValue("259");
  await show();
  expect(screen.getByText(/^Graph, 0:01/)).toBeInTheDocument();
  expect(screen.queryByRole("textbox", { name: /^Position/ })).toBeNull();
  expect(screen.getByRole("textbox", { name: /^Scale/ })).toBeInTheDocument();
});
