import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { captionTrack } from "../../../domain/captions";
import { moveTo, pressItem, releaseAt } from "../../../test/itemDrag";
import { createEditorStore, StoreContext } from "../../../state/store";
import { LANE_HEIGHT } from "../../keyframes/KeyLanes";
import { Timeline } from "../Timeline";
import { DEFAULT_PANEL_WIDTH, RULER_HEIGHT, timelineScale, timeToX, TRACK_AREA_LEFT } from "../timelineMath";
import { LIMITS } from "../../../app/layout/types";
// jsdom can't decode sound: draw these clips from fixed peaks (real decoding is covered in media/__tests__/peaks).
vi.mock("../../media/peaks", async (orig) => {
  const { fakePeaks } = await import("../../../test/fakePeaks");
  return { ...(await orig<object>()), usePeaks: () => fakePeaks };
});

const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
const timelineCss = readFileSync("src/features/timeline/Timeline.module.css", "utf8");

const FPS = 30;

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  return store;
}

/** What a drag says by the pointer; where it lands is in it for screen readers. */
const landing = () => {
  const el = screen.getByRole("status");
  expect(el).not.toHaveAttribute("data-warn");
  return el;
};
/** A refused move says why, as a warning. */
const refusal = () => {
  const el = screen.getByRole("status");
  expect(el).toHaveAttribute("data-warn");
  return el;
};
const clip = (name: RegExp) => screen.getAllByRole("button", { name }).find((el) => el.hasAttribute("data-clip-id"))!;
/** Ctrl+K (0045 split at the playhead), wherever focus is now. */
const splitKey = () => fireEvent.keyDown(document.activeElement ?? document.body, { key: "k", ctrlKey: true });
const press = (el: Element, opts: Partial<PointerEventInit> = {}) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 10, clientY: 10, ...opts });
  fireEvent.pointerUp(window, { button: 0, clientX: 10, clientY: 10 });
};

describe("Timeline", () => {
  it("shows tracks, clips and the precise timecode", async () => {
    await setup();
    // Icon-only headers: the reference is in each role button's name.
    expect(screen.getByRole("button", { name: "Track V2 role and colour" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Track A1 role and colour" })).toBeInTheDocument();
    expect(clip(/^product\.mp4, V2, 0:12 to 0:20/)).toBeInTheDocument();
    const timecode = document.querySelector('[aria-live="off"]')!;
    const sizer = timecode.querySelector(".sizer")!;
    expect(timecode.textContent!.replace(sizer.textContent!, "")).toBe("0:00.00 0:32.00");
    // An invisible all-zero copy holds the width, so the toolbar doesn't shift as the time runs.
    expect(sizer).toHaveAttribute("aria-hidden");
    expect(sizer.textContent).toBe("0:00.00");
    expect(screen.getByRole("button", { name: "Fit to width" })).toHaveAttribute("aria-pressed", "true");
  });

  it("calls a text clip Title, and its end can be dragged longer", async () => {
    const store = await setup();
    const title = () => store.getState().project!.sequence.clips.find((c) => c.id === "c-title")!;
    expect(clip(/^Title · Meet the walkthrough, V2, 0:00 to 0:04/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Missing media/ })).toBeNull();
    press(clip(/^Title · Meet the walkthrough, V2/));
    const before = title().duration;
    const handle = clip(/^Title · Meet the walkthrough, V2/).querySelector('[data-edge="end"]')!;
    fireEvent.pointerDown(handle, { button: 0, clientX: 100, clientY: 10 });
    fireEvent.pointerMove(window, { clientX: 400, clientY: 10 });
    fireEvent.pointerUp(window, { clientX: 400, clientY: 10 });
    await waitFor(() => expect(title().duration).toBeGreaterThan(before));
  });

  it("clicking a clip selects it and its linked partner; Alt selects just the one", async () => {
    const store = await setup();
    press(clip(/^interview-b\.mp4, V1/));
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-interview-a"]);
    expect(store.getState().selectedAssetId).toBe("m-interview");
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("aria-pressed", "true");
    press(clip(/^interview-b\.mp4, V1/), { altKey: true });
    // Already selected: Alt-click keeps the selection; select fresh with Alt from an empty selection.
    act(() => store.getState().selectClips([]));
    press(clip(/^interview-b\.mp4, V1/), { altKey: true });
    expect(store.getState().selectedClipIds).toEqual(["c-interview"]);
    press(clip(/^product\.mp4/), { shiftKey: true });
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-product"]);
  });

  it("an edge press on an unselected clip selects it (and its partner) like a body press; Shift adds", async () => {
    const store = await setup();
    act(() => store.getState().selectClips([]));
    const seq = store.getState().project!.sequence;
    press(clip(/^interview-b\.mp4, V1/).querySelector('[data-edge="start"]')!);
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-interview-a"]);
    // A click without movement selects only; nothing is trimmed.
    await act(async () => {});
    expect(store.getState().project!.sequence).toBe(seq);
    press(clip(/^product\.mp4/).querySelector('[data-edge="end"]')!, { shiftKey: true });
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-interview-a", "c-product"]);
    // Alt on an edge selects just that clip, without its partner.
    act(() => store.getState().selectClips([]));
    press(clip(/^interview-b\.mp4, V1/).querySelector('[data-edge="end"]')!, { altKey: true });
    expect(store.getState().selectedClipIds).toEqual(["c-interview"]);
  });

  it("an Alt-drag on an edge of a linked clip trims only that clip", async () => {
    const store = await setup();
    const dur = (id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!.duration;
    const [picture, sound] = [dur("c-interview"), dur("c-interview-a")];
    const edge = clip(/^interview-b\.mp4, V1/).querySelector('[data-edge="end"]')!;
    fireEvent.pointerDown(edge, { button: 0, altKey: true, clientX: 500, clientY: 10 });
    fireEvent.pointerMove(window, { clientX: 440, clientY: 10 });
    fireEvent.pointerUp(window, { clientX: 440, clientY: 10 });
    await waitFor(() => expect(dur("c-interview")).toBeLessThan(picture));
    expect(dur("c-interview-a")).toBe(sound);
    expect(store.getState().selectedClipIds).toEqual(["c-interview"]);
  });

  it("a clip 12 px wide or less has no trim zones, so the whole clip selects and moves it", async () => {
    const store = await setup();
    // 10 frames at Fit on the 32 s cut is under 12 px wide.
    await act(async () => void (await store.getState().edit({ type: "trim", clipId: "c-product", edge: "end", delta: 10 - 8 * FPS }, "Trim")));
    const el = clip(/^product\.mp4/);
    expect(parseFloat(el.style.width)).toBeLessThanOrEqual(12);
    expect(el.querySelectorAll("[data-edge]")).toHaveLength(0);
    act(() => store.getState().selectClips([]));
    const before = store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!.start;
    fireEvent.pointerDown(el, { button: 0, clientX: 10, clientY: 10 });
    expect(store.getState().selectedClipIds).toEqual(["c-product"]);
    fireEvent.pointerMove(window, { clientX: 70, clientY: 10 });
    fireEvent.pointerUp(window, { clientX: 70, clientY: 10 });
    await waitFor(() => expect(store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!.start).toBeGreaterThan(before));
  });

  it("Delete removes a selected caption and leaves a gap; a locked track keeps it (18)", async () => {
    const store = await setup();
    const cues = [
      { id: "q1", start: 0, end: 30, text: "One." },
      { id: "q2", start: 30, end: 60, text: "Two." },
    ];
    await act(() => store.getState().edit({ type: "setCaptions", captions: captionTrack(cues) }, "x"));
    act(() => store.getState().selectCue("q1"));
    await act(async () => {
      fireEvent.keyDown(document.body, { key: "Delete" });
    });
    expect(store.getState().project!.sequence.captions!.cues).toEqual([cues[1]]);
    expect(store.getState().selectedCueId).toBeNull();
    expect(store.getState().toast?.text).toBe("Deleted the caption at 0:00");
    await act(() => store.getState().edit({ type: "captionTrack", patch: { locked: true } }, "x"));
    act(() => store.getState().selectCue("q2"));
    await act(async () => {
      fireEvent.keyDown(document.body, { key: "Delete" });
    });
    expect(store.getState().project!.sequence.captions!.cues).toEqual([cues[1]]);
  });

  it("Delete removes the selection and Undo restores it", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const el = clip(/^product\.mp4/);
    el.focus();
    await act(async () => {
      fireEvent.keyDown(el, { key: "Delete" });
    });
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(false));
    expect(store.getState().toast?.text).toBe("Deleted product.mp4");
    // Undo lives in the editor top bar (decision 0037); call it directly here.
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(true);
  });

  it("splits clips under the playhead into two", async () => {
    const store = await setup();
    act(() => store.getState().seek(13 * FPS));
    press(clip(/^product\.mp4/));
    await act(async () => fireEvent.keyDown(clip(/^product\.mp4/), { key: "k", ctrlKey: true }));
    const products = store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-product");
    expect(products).toHaveLength(2);
    expect(products.map((c) => [c.start, c.duration])).toEqual([
      [12 * FPS, FPS],
      [13 * FPS, 7 * FPS],
    ]);
    expect(store.getState().toast?.text).toBe("Split product.mp4 at 0:13");
  });

  it("Ctrl+B (CapCut's) splits like Ctrl+K with the timeline focused; S toggles snapping and no longer splits", async () => {
    const store = await setup();
    act(() => store.getState().seek(10 * FPS));
    const before = store.getState().project!.sequence.clips.length;
    const el = clip(/^interview-b\.mp4, V1/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "s" }));
    expect(store.getState().snapping).toBe(false);
    expect(store.getState().project!.sequence.clips).toHaveLength(before);
    await act(async () => fireEvent.keyDown(el, { key: "b", ctrlKey: true }));
    // Nothing selected: everything under the playhead (interview picture + sound, music) splits.
    await waitFor(() => expect(store.getState().project!.sequence.clips.length).toBe(before + 3));
  });

  it("Alt+arrow nudges the selection one frame, ignoring snapping", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const el = clip(/^product\.mp4/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "ArrowLeft", altKey: true }));
    await waitFor(() => expect(store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!.start).toBe(12 * FPS - 1));
    expect(store.getState().toast?.text).toBe("Moved product.mp4 1 frame earlier");
  });

  it("hiding a track toggles aria-pressed and dims its clips", async () => {
    const store = await setup();
    const hide = screen.getByRole("button", { name: "Hide V2" });
    expect(hide).toHaveAttribute("aria-pressed", "false");
    await act(async () => fireEvent.click(hide));
    expect(screen.getByRole("button", { name: "Show V2" })).toHaveAttribute("aria-pressed", "true");
    expect(clip(/^product\.mp4/)).toHaveAttribute("data-dim");
    expect(store.getState().toast?.text).toBe("Hid V2");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Mute A1" })));
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("data-dim");
  });

  it("locked tracks don't move or delete", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track V2 role and colour" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Lock" })));
    press(clip(/^product\.mp4/));
    expect(clip(/^product\.mp4/)).toHaveAttribute("data-locked");
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete selection" })));
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-product")).toBe(true);
  });

  it("while an edge is dragged in, the clip stays and what goes is drawn over it and its sound; the readout says the rest", async () => {
    const store = await setup();
    const el = clip(/^interview-b\.mp4, V1/);
    const width = el.style.width;
    const edge = el.querySelector('[data-edge="end"]')!;
    fireEvent.pointerDown(edge, { button: 0, clientX: 400, clientY: 50 });
    fireEvent.pointerMove(window, { clientX: 300, clientY: 50 });
    expect(clip(/^interview-b\.mp4, V1/).style.width).toBe(width);
    expect([...document.querySelectorAll<HTMLElement>("[data-gone]")].map((g) => g.dataset.gone)).toEqual(["c-interview", "c-interview-a"]);
    expect(screen.getByRole("status")).toHaveTextContent(/^Ends 0:\d\d\.\d\d[\d.]+ s long, \u2212[\d.]+ s$/);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(document.querySelector("[data-gone]")).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();
    expect(store.getState().canUndo).toBe(false);
  });

  it("the razor says where it would cut, and picking what it would take, before the press", async () => {
    const store = await setup();
    const el = clip(/^interview-b\.mp4, V1/);
    el.getBoundingClientRect = () => DOMRect.fromRect({ x: 200, y: 60, width: 500, height: 52 });
    act(() => store.getState().setTool("razor"));
    fireEvent.pointerMove(el, { clientX: 300, clientY: 80 });
    expect(screen.getByRole("status")).toHaveTextContent(/^Split at 0:\d\d\.\d\dwith its sound$/);
    act(() => store.getState().setTool("select"));
    expect(screen.queryByRole("status")).toBeNull();
    act(() => store.getState().startPick());
    fireEvent.pointerMove(el, { clientX: 300, clientY: 80 });
    expect(screen.getAllByRole("status").map((x) => x.textContent)).toContain("interview-b.mp40:06.00 to 0:24.00");
  });

  it("clicking an empty lane clears the selection", async () => {
    const store = await setup();
    press(clip(/^product\.mp4/));
    const lane = clip(/^product\.mp4/).parentElement!;
    fireEvent.pointerDown(lane, { button: 0 });
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("a Ctrl+wheel stopped at a zoom limit leaves no pointer anchor behind: the next Zoom in anchors at the playhead", async () => {
    const store = await setup();
    act(() => store.getState().seek(10 * FPS));
    const scroller = screen.getByTestId("timeline-scroller");
    const zoomIn = () => {
      fireEvent.keyDown(document.body, { key: "=" });
      return scroller.scrollLeft;
    };
    const anchored = zoomIn();
    fireEvent.keyDown(document.body, { key: "Z", shiftKey: true });
    expect(store.getState().zoom).toBe(1);
    // Zooming out past Fit: clamped, nothing changes.
    fireEvent.wheel(scroller, { ctrlKey: true, deltaY: 400, clientX: 700 });
    expect(store.getState().zoom).toBe(1);
    expect(zoomIn()).toBe(anchored);
  });

  it("zoom controls and Shift+Z fit", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Zoom in" }));
    expect(store.getState().zoom).toBe(2);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" }); // the menu stays for the next step
    expect(screen.getByRole("button", { name: "Fit to width" })).toHaveAttribute("aria-pressed", "false");
    fireEvent.keyDown(document.body, { key: "Z", shiftKey: true });
    expect(store.getState().zoom).toBe(1);
  });
});

/* Placement: drags and drops never stack two clips on one track. */

const row = (id: string) => document.querySelector<HTMLElement>(`[data-track-id="${id}"]`)!;
const refs = (store: Awaited<ReturnType<typeof setup>>) => store.getState().project!.sequence.tracks.map((t) => t.ref);
const clipById = (store: Awaited<ReturnType<typeof setup>>, id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!;
/** jsdom has no layout: say which track row the pointer is over. */
const hover = (id: string | (() => HTMLElement)) => {
  const el = () => (typeof id === "string" ? row(id) : id());
  Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => el() });
};
/** A Media item picked up for a pointer drag onto the timeline. */
const asset = (assetId: string, label = assetId) => ({ kind: "asset" as const, assetId, label });
/** Press a clip and move the pointer vertically only (zero time delta). */
const startDrag = (el: Element) => {
  fireEvent.pointerDown(el, { button: 0, clientX: 100, clientY: 100 });
  act(() => {
    fireEvent.pointerMove(window, { clientX: 100, clientY: 140 });
  });
};

describe("Timeline layout stability", () => {
  afterEach(() => {
    delete (HTMLElement.prototype as { getBoundingClientRect?: unknown }).getBoundingClientRect;
  });

  it("keeps what the toolbar has no button for in its menu", async () => {
    const store = await setup();
    const tools = screen.getByRole("toolbar", { name: "Timeline tools" });
    // The tools, the trims and the Mixer are in the rail.
    expect([...tools.querySelectorAll("button, input")].map((el) => el.getAttribute("aria-label"))).toEqual(["Add track", "Row height", "Fit to width", "Zoom", "More timeline options"]);
    expect(tools).toHaveTextContent("0:00.00");
    fireEvent.click(screen.getByRole("button", { name: "More timeline options" }));
    // It can't be used with nothing selected, and says why.
    const remove = screen.getByRole("menuitem", { name: "Delete selection" });
    expect(remove).toHaveAttribute("aria-disabled", "true");
    expect(remove).toHaveAttribute("title", "Nothing is selected on an unlocked track.");
    act(() => store.getState().selectClips(["c-beach"]));
    expect(screen.getAllByRole("menuitem").map((el) => el.querySelector(".text")!.textContent)).toEqual(["Split every track", "Zoom in", "Zoom out", "Fit timeline", "Delete selection"]);
    expect(screen.getByRole("menuitem", { name: "Zoom in" })).toBeEnabled();
    expect(screen.getByRole("menuitem", { name: "Zoom out" })).toBeDisabled();
    expect(screen.getByRole("menuitemcheckbox", { name: "Snapping" })).toHaveAttribute("aria-checked", "true");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete selection" })));
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-beach")).toBe(false));
  });

  it("changes the rows' height from its own popover", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Row height" }));
    fireEvent.change(screen.getByRole("slider", { name: "Row height" }), { target: { value: "0.5" } });
    expect(store.getState().rowScale).toBeCloseTo(2 ** 0.5);
    expect(screen.getByRole("button", { name: "Fit every row" })).toBeEnabled();
  });

  it("fits to the scroller's width rounded down, so a fractional width never overflows", async () => {
    // A 125%-scaled window: the scroller is 1095.6 px wide.
    const real = Element.prototype.getBoundingClientRect;
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      return this.dataset.testid === "timeline-scroller" ? DOMRect.fromRect({ width: 1095.6, height: 240 }) : real.call(this);
    };
    await setup();
    const content = screen.getByTestId("timeline-scroller").firstElementChild as HTMLElement;
    expect(parseFloat(content.style.width)).toBe(1095);
  });

  it("leaves room for a native vertical scrollbar (forced colors), so Fit never forces a horizontal one", async () => {
    // Contrast themes keep the native bars: 15 px of the 1095.6 px scroller is the vertical bar.
    const real = Element.prototype.getBoundingClientRect;
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      return this.dataset.testid === "timeline-scroller" ? DOMRect.fromRect({ width: 1095.6, height: 240 }) : real.call(this);
    };
    const size = (prop: "offsetWidth" | "clientWidth", px: number) =>
      vi.spyOn(HTMLElement.prototype, prop, "get").mockImplementation(function (this: HTMLElement) {
        return this.dataset.testid === "timeline-scroller" ? px : 0;
      });
    const spies = [size("offsetWidth", 1096), size("clientWidth", 1081)];
    try {
      await setup();
      const scroller = screen.getByTestId("timeline-scroller");
      const content = scroller.firstElementChild as HTMLElement;
      expect(parseFloat(content.style.width)).toBe(1080);
      expect(parseFloat(content.style.width)).toBeLessThanOrEqual(scroller.clientWidth);
    } finally {
      for (const s of spies) s.mockRestore();
    }
  });

  it("moves the playhead with a transform only", async () => {
    const store = await setup();
    const head = document.querySelector<HTMLElement>("[data-playhead-line]")!;
    const before = { left: head.style.left, width: head.style.width, height: head.style.height };
    act(() => store.getState().seek(10 * FPS));
    expect(head.style.left).toBe(before.left);
    expect(head.style.height).toBe(before.height);
    const ppf = timelineScale(DEFAULT_PANEL_WIDTH, 32 * FPS, 1, FPS).pxPerFrame;
    expect(parseFloat(head.style.transform.slice("translateX(".length))).toBeCloseTo(TRACK_AREA_LEFT + timeToX(10 * FPS, ppf), 6);
  });

});

describe("Timeline placement", () => {
  afterEach(() => {
    delete (document as unknown as { elementFromPoint?: unknown }).elementFromPoint;
  });

  it("drags linked picture V1 → V2 with no time change: V2 is busy, so it previews and lands on a new V3; sound stays on A1; one undo", async () => {
    const store = await setup();
    const before = store.getState().project!.sequence;
    hover("t-v2");
    startDrag(clip(/^interview-b\.mp4, V1/));
    // Exact landing previewed: a ghost V3 and the readout; nothing is created yet.
    expect(screen.getByLabelText("New track V3, added on drop")).toBeInTheDocument();
    expect(landing()).toHaveTextContent("Lands on V3 (new track) · sound on A1 · Shows over product.mp4.");
    expect(refs(store)).toEqual(["V2", "V1", "A1", "A2"]);
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    await waitFor(() => expect(refs(store)).toEqual(["V3", "V2", "V1", "A1", "A2"]));
    expect(clipById(store, "c-interview")).toMatchObject({ trackId: "t-v3", start: 6 * FPS });
    expect(clipById(store, "c-interview-a")).toMatchObject({ trackId: "t-a1", start: 6 * FPS });
    expect(clipById(store, "c-product").trackId).toBe("t-v2");
    expect(store.getState().toast?.text).toBe("Moved interview-b.mp4 to V3");
    // Undo lives in the editor top bar (decision 0037); call it directly here.
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence).toEqual(before);
  });

  it("drags linked picture to a free V2 when there is room", async () => {
    const store = await setup();
    await act(async () => store.getState().edit({ type: "delete", clipIds: ["c-product"] }, "Deleted"));
    hover("t-v2");
    startDrag(clip(/^interview-b\.mp4, V1/));
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    await waitFor(() => expect(clipById(store, "c-interview").trackId).toBe("t-v2"));
    expect(clipById(store, "c-interview-a").trackId).toBe("t-a1");
    expect(refs(store)).toEqual(["V2", "V1", "A1", "A2"]);
  });

  it("drags linked sound A1 → A3; the picture keeps its track and sync", async () => {
    const store = await setup();
    // The demo's A2 holds the music bed, so the free sound track to drag to is a new A3.
    const a3 = { id: "t-a3", ref: "A3", role: "audio" as const, initialRole: "audio" as const, hidden: false, muted: false, locked: false, soloed: false, color: null };
    await act(async () => store.getState().edit({ type: "addTrack", track: a3, index: 4 }, "Added A3"));
    hover("t-a3");
    startDrag(clip(/^interview-b\.mp4, A1/));
    expect(landing()).toHaveTextContent("Lands on V1 · sound on A3");
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    await waitFor(() => expect(clipById(store, "c-interview-a").trackId).toBe("t-a3"));
    expect(clipById(store, "c-interview")).toMatchObject({ trackId: "t-v1", start: 6 * FPS });
    // Back up to A1 the same way.
    hover("t-a1");
    startDrag(clip(/^interview-b\.mp4, A3/));
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    await waitFor(() => expect(clipById(store, "c-interview-a").trackId).toBe("t-a1"));
  });

  it("Esc during a drag cancels with no change and no new tracks", async () => {
    const store = await setup();
    const before = store.getState().project!.sequence;
    hover("t-v2");
    startDrag(clip(/^interview-b\.mp4, V1/));
    expect(screen.getByLabelText("New track V3, added on drop")).toBeInTheDocument();
    act(() => {
      fireEvent.keyDown(window, { key: "Escape" });
    });
    expect(screen.queryByLabelText("New track V3, added on drop")).toBeNull();
    fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 });
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState().canUndo).toBe(false);
  });

  it("a release where nothing changed is not an edit", async () => {
    const store = await setup();
    hover("t-v1");
    startDrag(clip(/^interview-b\.mp4, V1/));
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    expect(store.getState().canUndo).toBe(false);
    expect(store.getState().toast).toBeNull();
  });

  it("a wider selection that would collide is refused: the preview and the toast say why, nothing moves", async () => {
    const store = await setup();
    act(() => store.getState().toggleSnapping());
    press(clip(/^street\.mov/));
    press(clip(/^product\.mp4/), { shiftKey: true });
    const before = store.getState().project!.sequence;
    const ppf = timelineScale(DEFAULT_PANEL_WIDTH, 32 * FPS, 1, FPS).pxPerFrame;
    const dx = timeToX(6 * FPS, ppf);
    hover("t-v1");
    // 6 s later, street would land on the interview on V1.
    fireEvent.pointerDown(clip(/^street\.mov/), { button: 0, clientX: 100, clientY: 100 });
    act(() => {
      fireEvent.pointerMove(window, { clientX: 100 + dx, clientY: 100 });
    });
    const why = "Can't move: street.mov would overlap interview-b.mp4 on V1.";
    expect(refusal()).toHaveTextContent(why);
    expect(screen.queryByLabelText(/^New track/)).toBeNull();
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100 + dx, clientY: 100 }));
    expect(store.getState().toast?.text).toBe(why);
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState().canUndo).toBe(false);
    // The same selection nudged one frame later is refused the same way.
    act(() => store.getState().dismissToast());
    const el = clip(/^street\.mov/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "ArrowRight", altKey: true }));
    expect(store.getState().toast?.text).toBe(why);
    expect(store.getState().project!.sequence).toBe(before);
  });

  it("a wider selection released over another track with no time change is not an edit", async () => {
    const store = await setup();
    press(clip(/^street\.mov/));
    press(clip(/^product\.mp4/), { shiftKey: true });
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-product", "c-street"]);
    hover("t-v2");
    startDrag(clip(/^street\.mov/));
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    expect(store.getState().canUndo).toBe(false);
    expect(clipById(store, "c-street").trackId).toBe("t-v1");
  });

  it("blocks a move onto a locked track and says why", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track V2 role and colour" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Lock" })));
    const before = store.getState().project!.sequence;
    hover("t-v2");
    startDrag(clip(/^interview-b\.mp4, V1/));
    expect(refusal()).toHaveTextContent("V2 is locked.");
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 100, clientY: 140 }));
    expect(store.getState().project!.sequence).toEqual(before);
    expect(store.getState().toast?.text).toBe("V2 is locked.");
  });

  it("beach repro: dropping beach-01.mov at 0:02 lands on V3 with its sound on A3; originals unchanged; one undo removes the tracks", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().selectAsset("m-beach");
    });
    const before = store.getState().project!.sequence;
    const ppf = timelineScale(DEFAULT_PANEL_WIDTH, 32 * FPS, 1, FPS).pxPerFrame;
    const clientX = timeToX(2 * FPS, ppf);
    pressItem(asset("m-beach", "beach-01.mov"));
    moveTo(row("t-v2"), clientX);
    expect(screen.getByLabelText("New track V3, added on drop")).toBeInTheDocument();
    // A1 holds the interview's sound and A2 the music bed: the sound gets a new A3.
    expect(screen.getByLabelText("New track A3, added on drop")).toBeInTheDocument();
    const readout = landing();
    expect(readout).toHaveTextContent("Places · 0:02:00 – 0:22:00 · V3 (new track) · sound on A3 (new track)");
    expect(readout).toHaveTextContent("Shows over product.mp4.");
    expect(refs(store)).toEqual(["V2", "V1", "A1", "A2"]);
    await releaseAt(row("t-v2"), clientX);
    await waitFor(() => expect(refs(store)).toEqual(["V3", "V2", "V1", "A1", "A2", "A3"]));
    const seq = store.getState().project!.sequence;
    const added = seq.clips.filter((c) => c.assetId === "m-beach" && !before.clips.some((b) => b.id === c.id));
    expect(added.map((c) => [c.trackId, c.start])).toEqual([
      ["t-v3", 2 * FPS],
      ["t-a3", 2 * FPS],
    ]);
    expect(added[0]!.linkId).toBe(added[1]!.linkId);
    expect(seq.clips.filter((c) => !added.includes(c))).toEqual(before.clips);
    expect(store.getState().toast?.text).toBe("Added beach-01.mov at 0:02");
    // Undo lives in the editor top bar (decision 0037); call it directly here.
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence).toEqual(before);
    expect(store.getState().canUndo).toBe(false);
  });

  it("a drop on a ghost track lands on that new track", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().selectAsset("m-music");
    });
    const ppf = timelineScale(DEFAULT_PANEL_WIDTH, 32 * FPS, 1, FPS).pxPerFrame;
    pressItem(asset("m-music"));
    // A1 and A2 (the music bed) are busy at 0:10: the audio-only clip previews on a new A3.
    moveTo(row("t-a1"), timeToX(10 * FPS, ppf));
    const ghost = screen.getByLabelText("New track A3, added on drop");
    moveTo(ghost, timeToX(10 * FPS, ppf));
    expect(landing()).toHaveTextContent("A3 (new track)");
    await releaseAt(ghost, timeToX(10 * FPS, ppf));
    await waitFor(() => expect(refs(store)).toEqual(["V2", "V1", "A1", "A2", "A3"]));
    expect(store.getState().project!.sequence.clips.find((c) => c.assetId === "m-music" && c.id !== "c-music")!.trackId).toBe("t-a3");
  });
});

describe("Timeline split", () => {
  afterEach(() => {
    delete (document as unknown as { elementFromPoint?: unknown }).elementFromPoint;
  });
  const ppf = () => timelineScale(DEFAULT_PANEL_WIDTH, 32 * FPS, 1, FPS).pxPerFrame;
  const noOverlaps = (store: Awaited<ReturnType<typeof setup>>) => {
    const { clips } = store.getState().project!.sequence;
    for (const a of clips)
      for (const b of clips)
        if (a !== b && a.trackId === b.trackId) expect(a.start >= b.start + b.duration || b.start >= a.start + a.duration, `${a.id} overlaps ${b.id}`).toBe(true);
  };

  it("splits the selected linked clip at the playhead; moving the right half leaves the left; undo and redo", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().seek(13 * FPS);
    });
    press(clip(/^interview-b\.mp4, V1/));
    await act(async () => splitKey());
    expect(store.getState().toast?.text).toBe("Split interview-b.mp4 at 0:13");
    const after = store.getState().project!.sequence;
    const halves = after.clips.filter((c) => c.assetId === "m-interview");
    expect(halves).toHaveLength(4);
    expect(after.clips.find((c) => c.id === "c-product")).toMatchObject({ start: 12 * FPS, duration: 8 * FPS });
    const right = halves.find((c) => c.trackId === "t-v1" && c.start === 13 * FPS)!;
    // Drag the right half 1 s later (horizontal only): the left half stays put.
    hover("t-v1");
    const el = document.querySelector(`[data-clip-id="${right.id}"]`)!;
    fireEvent.pointerDown(el, { button: 0, clientX: 300, clientY: 100 });
    act(() => {
      fireEvent.pointerMove(window, { clientX: 300 + timeToX(FPS, ppf()), clientY: 100 });
    });
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 300 + timeToX(FPS, ppf()), clientY: 100 }));
    await waitFor(() => expect(clipById(store, right.id).start).toBe(14 * FPS));
    expect(clipById(store, "c-interview")).toMatchObject({ start: 6 * FPS, duration: 7 * FPS, trackId: "t-v1" });
    expect(clipById(store, "c-interview-a")).toMatchObject({ start: 6 * FPS, duration: 7 * FPS, trackId: "t-a1" });
    noOverlaps(store);
    // Undo the move, then the split: one interview clip again.
    // Undo lives in the editor top bar (decision 0037); call it directly here.
    await act(async () => void (await store.getState().undo()));
    // Undo lives in the editor top bar (decision 0037); call it directly here.
    await act(async () => void (await store.getState().undo()));
    const restored = store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-interview");
    expect(restored.map((c) => [c.id, c.start, c.duration])).toEqual([
      ["c-interview", 6 * FPS, 18 * FPS],
      ["c-interview-a", 6 * FPS, 18 * FPS],
    ]);
    // Redo (demo mode) re-applies the split exactly.
    await act(async () => {
      await store.getState().redo();
    });
    expect(store.getState().project!.sequence).toEqual(after);
  });

  it("a selection not under the playhead splits nothing and says so", async () => {
    const store = await setup();
    act(() => store.getState().seek(13 * FPS));
    press(clip(/^street\.mov/));
    const before = store.getState().project!.sequence;
    const el = clip(/^street\.mov/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "k", ctrlKey: true }));
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState().toast?.text).toBe("Nothing selected is under the playhead.");
  });

  it("skips locked tracks with a message", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track V2 role and colour" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Lock" })));
    act(() => store.getState().seek(13 * FPS));
    press(clip(/^product\.mp4/));
    const el = clip(/^product\.mp4/);
    el.focus();
    await act(async () => fireEvent.keyDown(el, { key: "k", ctrlKey: true }));
    expect(store.getState().toast?.text).toBe("V2 is locked.");
    expect(store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-product")).toHaveLength(1);
    // A linked partner on a locked track: the picture splits, the sound is skipped and named.
    await act(async () => store.getState().edit({ type: "track", trackId: "t-a1", patch: { locked: true } }, "Locked A1"));
    press(clip(/^interview-b\.mp4, V1/));
    await act(async () => splitKey());
    expect(store.getState().toast?.text).toBe("Split interview-b.mp4 at 0:13 · skipped locked A1");
    const seq = store.getState().project!.sequence;
    expect(seq.clips.filter((c) => c.trackId === "t-v1" && c.assetId === "m-interview")).toHaveLength(2);
    expect(seq.clips.filter((c) => c.trackId === "t-a1" && c.assetId === "m-interview")).toHaveLength(1);
  });

  it("founder's sequence: beach dropped at 0:03 over product, split at 0:17 — nothing overlaps, product is intact", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().selectAsset("m-beach");
    });
    pressItem(asset("m-beach"));
    moveTo(row("t-v2"), timeToX(3 * FPS, ppf()));
    await releaseAt(row("t-v2"), timeToX(3 * FPS, ppf()));
    await waitFor(() => expect(refs(store)).toEqual(["V3", "V2", "V1", "A1", "A2", "A3"]));
    noOverlaps(store);
    act(() => store.getState().seek(17 * FPS));
    // The drop selected the new picture and its sound.
    await act(async () => splitKey());
    expect(store.getState().toast?.text).toBe("Split beach-01.mov at 0:17");
    noOverlaps(store);
    const seq = store.getState().project!.sequence;
    const cut = (trackId: string) => seq.clips.filter((c) => c.trackId === trackId).map((c) => [c.start / FPS, (c.start + c.duration) / FPS]);
    expect(cut("t-v3")).toEqual([
      [3, 17],
      [17, 23],
    ]);
    expect(cut("t-a3")).toEqual([
      [3, 17],
      [17, 23],
    ]);
    expect(seq.clips.find((c) => c.id === "c-product")).toMatchObject({ trackId: "t-v2", start: 12 * FPS, duration: 8 * FPS });
    expect(seq.clips.find((c) => c.id === "c-interview")).toMatchObject({ start: 6 * FPS, duration: 18 * FPS });
  });

  it("F4: beach dropped on V2 at 0:01 goes to V3 with its sound on A3, nothing stacked; a no-selection split cuts every clip under the playhead, each on its own row", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().selectAsset("m-beach");
    });
    pressItem(asset("m-beach"));
    moveTo(row("t-v2"), timeToX(FPS, ppf()));
    await releaseAt(row("t-v2"), timeToX(FPS, ppf()));
    await waitFor(() => expect(refs(store)).toEqual(["V3", "V2", "V1", "A1", "A2", "A3"]));
    const seq = store.getState().project!.sequence;
    const beach = seq.clips.filter((c) => c.assetId === "m-beach" && c.id !== "c-beach");
    expect(beach.map((c) => [c.trackId, c.start, c.duration])).toEqual([
      ["t-v3", FPS, 20 * FPS],
      ["t-a3", FPS, 20 * FPS],
    ]);
    expect(beach[0]!.linkId).toBe(beach[1]!.linkId);
    // V2 and A1 hold only what they held before: nothing is stacked on them in the timeline.
    expect(seq.clips.filter((c) => c.trackId === "t-v2").map((c) => c.id)).toEqual(["c-product", "c-title", "c-still"]);
    expect(seq.clips.filter((c) => c.trackId === "t-a1").map((c) => c.id)).toEqual(["c-interview-a"]);
    noOverlaps(store);
    // No selection: every clip under the playhead is cut (as before), one per row, and nothing ends up overlapping.
    act(() => {
      store.getState().selectClips([]);
      store.getState().seek(15 * FPS);
    });
    await act(async () => splitKey());
    noOverlaps(store);
    const cutRows = store.getState().project!.sequence.clips.filter((c) => c.start === 15 * FPS).map((c) => c.trackId).sort();
    expect(cutRows).toEqual(["t-a1", "t-a2", "t-a3", "t-v1", "t-v2", "t-v3"]);
  });

  it("F5: dragging the split right half 1.3 s later never overlaps beach on V1; it is routed to a free track", async () => {
    const store = await setup();
    act(() => {
      store.getState().toggleSnapping();
      store.getState().seek(17 * FPS + 8);
    });
    press(clip(/^interview-b\.mp4, V1/));
    await act(async () => splitKey());
    const right = store.getState().project!.sequence.clips.find((c) => c.trackId === "t-v1" && c.start === 17 * FPS + 8)!;
    const rightSound = store.getState().project!.sequence.clips.find((c) => c.trackId === "t-a1" && c.start === 17 * FPS + 8)!;
    const shift = 39; // 1.3 s
    hover("t-v1");
    const el = document.querySelector(`[data-clip-id="${right.id}"]`)!;
    fireEvent.pointerDown(el, { button: 0, clientX: 300, clientY: 100 });
    act(() => {
      fireEvent.pointerMove(window, { clientX: 300 + timeToX(shift, ppf()), clientY: 100 });
    });
    // Preview says where it lands: V1 is taken by beach at 0:24, V2 by product, so a new V3.
    expect(landing()).toHaveTextContent("Lands on V3 (new track) · sound on A1");
    await act(async () => fireEvent.pointerUp(window, { button: 0, clientX: 300 + timeToX(shift, ppf()), clientY: 100 }));
    await waitFor(() => expect(clipById(store, right.id).start).toBe(17 * FPS + 8 + shift));
    expect(clipById(store, right.id).trackId).toBe("t-v3");
    expect(clipById(store, right.id).duration).toBe(right.duration);
    // Its sound moves in sync and stays on A1, where nothing is in the way.
    expect(clipById(store, rightSound.id)).toMatchObject({ trackId: "t-a1", start: 17 * FPS + 8 + shift });
    expect(clipById(store, "c-beach")).toMatchObject({ trackId: "t-v1", start: 24 * FPS, duration: 8 * FPS });
    noOverlaps(store);
  });

  it("draws flat 76 px heads: the kind, then the eye or the speaker, or the lock while it is locked; beds behind the clips", async () => {
    await setup();
    expect(/\.toolbar\s*{([^}]*)}/.exec(timelineCss)![1]).not.toMatch(/border/);
    // Undo is in the editor top bar (decision 0037), the tools in the rail.
    const tools = screen.getByRole("toolbar", { name: "Timeline tools" });
    expect(tools.querySelector("button")).toHaveAccessibleName("Add track");
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    // Headers have no card of their own: the panel colour, no radius.
    const header = /\.header\s*{([^}]*)}/.exec(timelineCss)![1]!;
    expect(header).toMatch(/background:\s*var\(--color-panel\)/);
    expect(header).not.toMatch(/border-radius/);
    // Beds: as round as the clips on them, no border.
    const lane = /^\.lane\s*{([^}]*)}/m.exec(timelineCss)![1]!;
    expect(lane).toMatch(/background:\s*var\(--clip-bed\)/);
    expect(lane).toMatch(/border-radius:\s*var\(--radius-clip\)/);
    expect(lane).not.toMatch(/border:/);
    expect(/^\.row\s*{([^}]*)}/m.exec(timelineCss)![1]).not.toMatch(/background/);
    const row = document.querySelector<HTMLElement>('[data-track-id="t-v1"]')!;
    const head = row.querySelector<HTMLElement>(".header")!;
    expect(head.style.width).toBe(`${TRACK_AREA_LEFT}px`);
    expect(TRACK_AREA_LEFT).toBe(76);
    const labels = (id: string) => [...document.querySelector(`[data-track-id="${id}"] .header`)!.children].map((k) => k.getAttribute("aria-label"));
    expect(labels("t-v1")).toEqual(["Track V1 role and colour", "Hide V1"]);
    // The name shows on hover (title) and keyboard focus (data-name).
    expect(head.firstElementChild).toHaveAttribute("data-name", "V1 · Video");
    expect(head).not.toHaveTextContent("V1");
    expect(labels("t-a1")).toEqual(["Track A1 role and colour", "Mute A1"]);
    // Locked: the lock takes the eye's place, and a click on it unlocks. Everything else is in the kind's menu.
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Lock" })));
    expect(labels("t-v1")).toEqual(["Track V1 role and colour", "Unlock V1"]);
    expect(screen.getByRole("button", { name: "Unlock V1" })).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Hide" })));
    expect(document.querySelector('[data-track-id="t-v1"] .lane')).toHaveAttribute("data-dim");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Unlock V1" })));
    expect(labels("t-v1")).toEqual(["Track V1 role and colour", "Show V1"]);
    const sound = document.querySelector<HTMLElement>('[data-track-id="t-a1"]')!;
    // Sound clips: the name on its own top line, the waveform across the clip below it (10D).
    const soundClip = sound.querySelector<HTMLElement>("[data-clip-id]")!;
    expect(soundClip.querySelector(":scope > svg.wave + .name")).not.toBeNull();
    expect(soundClip.querySelector("svg.wave")).toHaveAttribute("height", "42");
  });

  it("keeps the toolbar and the ruler out of the vertical scroll: only the track rows scroll", async () => {
    await setup();
    const scroller = screen.getByTestId("timeline-scroller");
    const toolbar = screen.getByRole("toolbar", { name: "Timeline tools" });
    // The toolbar sits outside the scroller altogether.
    expect(scroller.contains(toolbar)).toBe(false);
    // The ruler and the playhead's head live in a band that sticks to the top of the scroller,
    // in flow before the rows; the rows (header + lane together) are never inside it.
    const band = scroller.querySelector<HTMLElement>("[data-ruler-band]")!;
    expect(band.parentElement!.firstElementChild).toBe(band);
    expect(band.querySelector("[data-time-area]")).not.toBeNull();
    expect(band.querySelector("[data-playhead-head]")).not.toBeNull();
    const rows = scroller.querySelectorAll<HTMLElement>("[data-track-id]");
    expect(rows.length).toBeGreaterThan(0);
    for (const row of rows) {
      expect(band.contains(row)).toBe(false);
      expect(Number.parseFloat(row.style.top)).toBeGreaterThanOrEqual(RULER_HEIGHT);
      // Header and lane share the row, so they can't drift apart vertically.
      expect(row.querySelector(".header")).not.toBeNull();
      expect(row.querySelector(".lane")).not.toBeNull();
    }
    expect(timelineCss).toMatch(/\.rulerBand\s*{\s*position:\s*sticky;\s*top:\s*0;\s*z-index:\s*4;\s*height:\s*28px;/);
    expect(timelineCss).toMatch(/\.header\s*{\s*position:\s*sticky;\s*left:\s*0;/);
    // Both axes get overlay thumbs; the vertical one starts below the ruler.
    const wrap = scroller.parentElement!;
    expect(wrap.querySelector('[data-axis="x"]')).not.toBeNull();
    expect(wrap.querySelector<HTMLElement>('[data-axis="y"]')!.style.top).toBe(`${RULER_HEIGHT}px`);
  });

  it("lets the minimum timeline height show the toolbar, the ruler and one full track row", () => {
    // Toolbar 42 + ruler + tallest row 52 + bottom padding 4.
    expect(LIMITS.timeline.min).toBeGreaterThanOrEqual(42 + RULER_HEIGHT + 52 + 4);
  });

  it("runs the playhead shaft from under the ruler to the bottom of the panel, even when the tracks end early", async () => {
    await setup();
    const scroller = screen.getByTestId("timeline-scroller");
    const band = scroller.querySelector("[data-ruler-band]")!;
    const line = scroller.querySelector<HTMLElement>("[data-playhead-line]")!;
    // The head stays in the sticky ruler band; the line lives with the rows and is clipped by the scroller.
    expect(band.querySelector("[data-playhead-head]")).not.toBeNull();
    expect(band.contains(line)).toBe(false);
    expect(line.style.top).toBe(`${RULER_HEIGHT}px`);
    // Bottom-anchored in the content, which is at least the scroller's height.
    expect(line.style.bottom).toBe("8px");
    expect(line.parentElement).toBe(scroller.querySelector("[data-timeline-content]"));
    expect(/\.content\s*{([^}]*)}/.exec(timelineCss)![1]).toMatch(/min-height:\s*100%/);
    // No scroller padding, which would make a filled panel scroll by 4 px.
    expect(/\.scroller\s*{([^}]*)}/.exec(timelineCss)![1]).not.toMatch(/padding/);
  });
});

describe("10D approved changes", () => {
  it("Tracks + adds an empty video or audio track as one undoable edit", async () => {
    const store = await setup();
    const before = store.getState().project!.sequence.tracks.map((t) => t.ref);
    fireEvent.click(screen.getByRole("button", { name: "Add track" }));
    // Only the two kinds (captions start from Captions), each with its icon.
    const items = [screen.getByRole("menuitem", { name: "Video track" }), screen.getByRole("menuitem", { name: "Sound track" })];
    expect(items[0]!.parentElement!.children).toHaveLength(2);
    expect(items.map((b) => b.querySelector("svg")!.getAttribute("class"))).toEqual([expect.stringContaining("lucide-film"), expect.stringContaining("lucide-music")]);
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Sound track" })));
    const after = store.getState().project!.sequence.tracks;
    expect(after).toHaveLength(before.length + 1);
    // A new sound row goes below the last one, empty, with the default role.
    expect(after.at(-1)).toMatchObject({ role: "audio", ref: expect.stringMatching(/^A\d$/) });
    fireEvent.click(screen.getByRole("button", { name: "Add track" }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Video track" })));
    expect(store.getState().project!.sequence.tracks[0]).toMatchObject({ role: "video", ref: expect.stringMatching(/^V\d$/) });
    await act(async () => void (await store.getState().undo()));
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence.tracks.map((t) => t.ref)).toEqual(before);
  });

  it("shows a chain between the icons of a picture and its sound while either is pointed at or focused", async () => {
    const store = await setup();
    const a1 = document.querySelector<HTMLElement>('[data-track-id="t-a1"]')!;
    const link = () => a1.querySelector<HTMLElement>("[class*=link]");
    const [picture, sound] = ["V1", "A1"].map((t) => screen.getByRole("button", { name: `Track ${t} role and colour` }));
    expect(link()).toBeNull();
    fireEvent.pointerEnter(picture!);
    expect(link()!.querySelector("svg")).not.toBeNull();
    fireEvent.pointerLeave(picture!);
    expect(link()).toBeNull();
    fireEvent.focus(sound!);
    // Between them by their real distance: a lane open above pushes A1 down, and the chain up by half of that.
    const closed = Number.parseFloat(link()!.style.top);
    const v1 = store.getState().project!.sequence.clips.find((c) => c.trackId === "t-v1")!;
    await act(() => store.getState().edit({ type: "keyframe", clipId: v1.id, target: { property: "scale" }, at: 0, set: { value: 100 } }, "x"));
    act(() => store.getState().toggleKeyLanes("t-v1"));
    expect(Number.parseFloat(link()!.style.top)).toBe(closed - LANE_HEIGHT / 2);
  });

  it("with no clips shows no rows and no playhead: Import media with no media, a drop hint with some", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().createProject("Empty", "C:\\demo");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    expect(document.querySelectorAll("[data-track-id]")).toHaveLength(0);
    expect(document.querySelector("[data-playhead-line]")).toBeNull();
    expect(document.querySelector("[data-playhead-head]")).toBeNull();
    const bed = screen.getByTestId("timeline-empty");
    expect(bed).toHaveTextContent("Drop films, sounds or pictures hereImport");
    // Nothing to zoom, cut or delete yet.
    expect(within(screen.getByRole("toolbar", { name: "Timeline tools" })).queryAllByRole("button")).toEqual([]);
    // Zero time and the one-minute guide stay.
    expect(screen.getByText("1:00")).toBeInTheDocument();
  });

  it("removing the last clip empties the timeline; dropping media on the empty bed places it at 0", async () => {
    const store = await setup();
    const ids = store.getState().project!.sequence.clips.map((c) => c.id);
    await act(async () => void (await store.getState().edit({ type: "delete", clipIds: ids }, "Deleted all")));
    const bed = screen.getByTestId("timeline-empty");
    expect(bed).toHaveTextContent("Drag media here to start the cut");
    // Empty: Import media and dropping are the only actions; no Tracks + to add rows that wouldn't show.
    expect(screen.queryByRole("button", { name: "Add track" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Import/ })).toBeNull();
    pressItem(asset("m-beach"));
    moveTo(bed, 600);
    // The hover preview replaces the bed with the rows the drop will make: release over whatever is there now.
    expect(screen.queryByTestId("timeline-empty")).toBeNull();
    await releaseAt(() => screen.getByTestId("timeline-scroller"), 600);
    await waitFor(() => expect(store.getState().project!.sequence.clips.some((c) => c.assetId === "m-beach" && c.start === 0)).toBe(true));
    expect(screen.queryByTestId("timeline-empty")).toBeNull();
  });

  it("states: the toolbar's buttons take the shared look, pointed at, pressed and unavailable", () => {
    const css = (file: string) => readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    const shared = css("src/components/Button.module.css");
    expect(shared).toMatch(/\.icon:hover:not\(:disabled\) { background: var\(--color-hover\)/);
    expect(shared).toMatch(/\.icon:active:not\(:disabled\) { background: var\(--color-pressed\)/);
    expect(shared).toMatch(/\.icon:disabled { color: var\(--color-icon-off\)/);
    expect(css("src/features/timeline/Timeline.module.css")).not.toMatch(/button\):(hover|active|disabled)/);
  });
});
