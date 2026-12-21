import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { EditorShell } from "../../../app/EditorShell";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

vi.mock("../../media/peaks", async (orig) => {
  const { fakePeaks } = await import("../../../test/fakePeaks");
  return { ...(await orig<object>()), usePeaks: () => fakePeaks };
});

const FPS = 30;

/** The walkthrough demo: V1 street 0–6, interview 6–24 (linked sound on A1), beach 24–32; V2 product 12–20. */
async function setup(at = 10 * FPS, shell = false) {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  store.setState({ frame: at });
  render(<StoreContext.Provider value={store}>{shell ? <EditorShell /> : <Timeline />}</StoreContext.Provider>);
  return store;
}
const key = (k: string, opts: KeyboardEventInit = {}) => act(async () => void fireEvent.keyDown(document.activeElement ?? document.body, { key: k, ...opts }));
const clipOf = (store: Awaited<ReturnType<typeof setup>>, id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id);
const el = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;

describe("Ripple trim and delete keys (13E)", () => {
  it("Q trims the selected clip's start to the playhead, closes the gap, parks at the join, one undo", async () => {
    const store = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await key("q");
    expect(clipOf(store, "c-interview")).toMatchObject({ start: 6 * FPS, duration: 14 * FPS, sourceIn: 14 * FPS });
    expect(clipOf(store, "c-beach")!.start).toBe(20 * FPS);
    expect(store.getState().frame).toBe(6 * FPS);
    expect(store.getState().toast?.text).toBe("Trimmed the start of interview-b.mp4 to the playhead");
    await act(async () => void (await store.getState().undo()));
    expect(clipOf(store, "c-interview")).toMatchObject({ start: 6 * FPS, duration: 18 * FPS, sourceIn: 10 * FPS });
    expect(clipOf(store, "c-beach")!.start).toBe(24 * FPS);
  });

  it("W trims the end; Shift+Delete and Alt+Backspace ripple delete; plain Delete leaves the gap", async () => {
    const store = await setup();
    act(() => store.getState().selectClips(["c-interview"]));
    await key("w");
    expect(clipOf(store, "c-interview")!.duration).toBe(4 * FPS);
    expect(clipOf(store, "c-beach")!.start).toBe(10 * FPS);
    act(() => store.getState().selectClips(["c-street"]));
    await key("Delete", { shiftKey: true });
    expect(clipOf(store, "c-street")).toBeUndefined();
    expect(clipOf(store, "c-interview")!.start).toBe(0);
    expect(clipOf(store, "c-interview-a")!.start).toBe(0); // its sound kept sync
    expect(store.getState().frame).toBe(0);
    act(() => store.getState().selectClips(["c-interview"]));
    await key("Backspace", { altKey: true });
    expect(clipOf(store, "c-beach")!.start).toBe(0);
    act(() => store.getState().selectClips(["c-beach"]));
    await key("Delete");
    expect(clipOf(store, "c-beach")).toBeUndefined();
  });

  it("a held key ripples once, and a second ripple while one is in flight is dropped", async () => {
    const store = await setup();
    act(() => store.getState().selectClips(["c-interview"]));
    await act(async () => {
      fireEvent.keyDown(document.body, { key: "w" });
      fireEvent.keyDown(document.body, { key: "w" }); // a fast second tap, before the first lands
      fireEvent.keyDown(document.body, { key: "w", repeat: true });
    });
    await act(async () => {});
    expect(clipOf(store, "c-interview")!.duration).toBe(4 * FPS);
    expect(clipOf(store, "c-beach")!.start).toBe(10 * FPS);
    // Held from the start: only the first press acts.
    act(() => store.getState().seek(8 * FPS));
    await key("w", { repeat: true });
    expect(clipOf(store, "c-interview")!.duration).toBe(4 * FPS);
  });

  it("leaves held keys it doesn't act on alone, and lets held zoom keys repeat", async () => {
    const store = await setup();
    // fireEvent returns false when the handler prevented the default.
    for (const k of ["Tab", "ArrowDown", "ArrowUp", "PageDown", "Home"]) expect(fireEvent.keyDown(document.body, { key: k, repeat: true })).toBe(true);
    const zoom = store.getState().zoom;
    await key("=");
    await key("=", { repeat: true });
    await key("=", { repeat: true });
    expect(store.getState().zoom).toBe(zoom * 8);
    await key("-", { ctrlKey: true });
    await key("-", { ctrlKey: true, repeat: true });
    expect(store.getState().zoom).toBe(zoom * 2);
  });

  it("refuses a ripple onto a locked track and says which", async () => {
    const store = await setup();
    await act(async () => void (await store.getState().edit({ type: "track", trackId: "t-a1", patch: { locked: true } }, "Locked A1")));
    act(() => store.getState().selectClips(["c-interview"]));
    const before = store.getState().project!.sequence;
    await key("q");
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState().toast?.text).toBe("A1 is locked, so nothing was rippled.");
    expect(screen.getByRole("button", { name: "Trim start to playhead" })).toBeDisabled();
  });
});

describe("playhead at the edge of the view", () => {
  it("hides under the track headers when scrolled past, and shows again over the lanes", async () => {
    await setup(10 * FPS);
    const line = document.querySelector<HTMLElement>("[data-playhead-line]")!;
    const head = document.querySelector<HTMLElement>("[data-playhead-head]")!;
    // The timeline's scroll viewport: the first child of OverlayScroll's wrapper.
    const el = document.querySelector<HTMLElement>("[data-overlay-scroll]")!.firstElementChild as HTMLElement;
    expect(el.contains(line)).toBe(true);
    const x = parseFloat(line.style.transform.replace(/[^\d.-]/g, "")) + 1;
    expect(line).not.toHaveAttribute("data-outside");
    act(() => {
      el.scrollLeft = x; // the playhead now sits under the 144 px headers
      el.dispatchEvent(new Event("scroll"));
    });
    expect(line).toHaveAttribute("data-outside");
    expect(line.style.visibility).toBe("hidden");
    expect(head.style.visibility).toBe("hidden");
    act(() => {
      el.scrollLeft = 0;
      el.dispatchEvent(new Event("scroll"));
    });
    expect(line).not.toHaveAttribute("data-outside");
    expect(line.style.visibility).toBe("");
  });
});

describe("0045 keys on the timeline", () => {
  it("V and C pick the tool; with the razor a click splits the clip and its sound there", async () => {
    const store = await setup();
    // The sound's volume line takes drags only with the Selection tool, so it can't swallow the razor's click.
    expect(el("c-interview-a").querySelector("[data-gain]")).not.toBeNull();
    await key("c");
    expect(store.getState().tool).toBe("razor");
    expect(el("c-interview-a").querySelector("[data-gain]")).toBeNull();
    expect(screen.getByRole("button", { name: "Razor tool" })).toHaveAttribute("aria-pressed", "true");
    const ppf = parseFloat(el("c-interview").style.left) / (6 * FPS);
    fireEvent.pointerDown(el("c-interview"), { button: 0, clientX: 15 * FPS * ppf, clientY: 10 });
    await act(async () => {});
    const halves = store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-interview");
    expect(halves).toHaveLength(4); // picture and sound, each in two
    expect(halves.some((c) => c.start === 15 * FPS)).toBe(true);
    await key("v");
    expect(store.getState().tool).toBe("select");
  });

  it("Ctrl+Shift+K splits everything under the playhead whatever is selected", async () => {
    const store = await setup(14 * FPS);
    act(() => store.getState().selectClips(["c-street"]));
    const before = store.getState().project!.sequence.clips.length;
    await key("K", { ctrlKey: true, shiftKey: true });
    // interview, its sound, product and music.
    expect(store.getState().project!.sequence.clips).toHaveLength(before + 4);
  });

  it("zooms with = and - (and Ctrl+), fits with \\ and Shift+Z", async () => {
    const store = await setup();
    await key("=");
    expect(store.getState().zoom).toBe(2);
    await key("=", { ctrlKey: true });
    expect(store.getState().zoom).toBe(4);
    await key("-");
    expect(store.getState().zoom).toBe(2);
    await key("\\");
    expect(store.getState().zoom).toBe(1);
    await key("=");
    await key("Z", { shiftKey: true });
    expect(store.getState().zoom).toBe(1);
  });

  it("S toggles snapping, arrows step a frame, Alt+Shift+arrows nudge 5 frames, Ctrl+A selects every clip", async () => {
    const store = await setup();
    await key("s");
    expect(store.getState().snapping).toBe(false);
    await key("ArrowRight");
    expect(store.getState().frame).toBe(10 * FPS + 1);
    await key("ArrowLeft");
    expect(store.getState().frame).toBe(10 * FPS);
    // `,` and `.` no longer step frames.
    await key(".");
    expect(store.getState().frame).toBe(10 * FPS);
    act(() => store.getState().selectClips(["c-product"]));
    await key("ArrowRight", { altKey: true, shiftKey: true });
    expect(clipOf(store, "c-product")!.start).toBe(12 * FPS + 5);
    await key("a", { ctrlKey: true });
    expect(store.getState().selectedClipIds).toHaveLength(store.getState().project!.sequence.clips.length);
  });

  /** The marked range in seconds, from where it's drawn. */
  const markedRange = () => {
    const ppf = parseFloat(el("c-interview").style.left) / (6 * FPS);
    const r = screen.getByTitle("Drag to the Agent to reference this range");
    const start = parseFloat(r.style.left) / ppf / FPS;
    return [Math.round(start * 100) / 100, Math.round((start + parseFloat(r.style.width) / ppf / FPS) * 100) / 100];
  };

  it("I and O mark a range on the timeline at the playhead", async () => {
    const store = await setup(4 * FPS);
    await key("i");
    act(() => store.getState().seek(9 * FPS));
    await key("o");
    expect(markedRange()).toEqual([4, 9]);
  });

  it("I with a range already marked moves its start and keeps its end", async () => {
    const store = await setup(9 * FPS);
    await key("o"); // 0–9
    expect(markedRange()).toEqual([0, 9]);
    act(() => store.getState().seek(3 * FPS));
    await key("i");
    expect(markedRange()).toEqual([3, 9]);
  });

  it("never fires while typing in a field, even one inside the timeline", async () => {
    const store = await setup();
    const zoom = screen.getByRole("slider", { name: "Zoom" }); // an input in the timeline's own toolbar
    zoom.focus();
    act(() => store.getState().selectClips(["c-interview"]));
    const before = store.getState().project!.sequence;
    for (const k of ["=", "q", "c", "ArrowRight"]) fireEvent.keyDown(zoom, { key: k });
    await act(async () => {});
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState()).toMatchObject({ zoom: 1, tool: "select", frame: 10 * FPS });
  });
});

describe("`,` inserts from the Source", () => {
  it("adds the Source's marked range at the timeline playhead", async () => {
    const store = await setup(40 * FPS, true);
    act(() => {
      store.getState().previewSource("m-harbor");
      store.getState().setSource({ markIn: 2 * FPS, markOut: 5 * FPS });
    });
    await key(",");
    const added = store.getState().project!.sequence.clips.filter((c) => c.assetId === "m-harbor");
    expect(added[0]).toMatchObject({ start: 40 * FPS, sourceIn: 2 * FPS, duration: 3 * FPS });
    expect(store.getState().playTarget).toBe("timeline");
  });
});
