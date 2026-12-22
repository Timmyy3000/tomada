import { act, fireEvent, render, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Clip, Track } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";
import { inView, useViewport, type Viewport } from "../viewport";

const view: Viewport = { x0: 100, x1: 200, y0: 0, y1: 0, left: 100 };

describe("what the timeline draws", () => {
  afterEach(() => vi.restoreAllMocks());

  it("draws what is in view, the next one on each side, and what is held", () => {
    const at = [0, 40, 90, 150, 210, 260, 400];
    const span = (x: number) => [x, x + 20] as const;
    expect(inView(at, view, span)).toEqual([40, 90, 150, 210]);
    expect(inView(at, view, span, (x) => x === 400)).toEqual([40, 90, 150, 210, 400]);
    expect(inView(at, { ...view, x0: -Infinity, x1: Infinity }, span)).toBe(at);
  });

  it("is the same object until something else is in view, so a drag draws no layer row again", () => {
    const el = document.createElement("div");
    vi.spyOn(el, "clientHeight", "get").mockReturnValue(300);
    const { result, rerender } = renderHook(() => useViewport({ current: el }, undefined));
    const was = result.current;
    rerender();
    expect(result.current).toBe(was);
    el.scrollTop = 900;
    act(() => void el.dispatchEvent(new Event("scroll")));
    expect(result.current).not.toBe(was);
  });

  it("leaves out rows and clips that are out of view, and draws them once scrolled to", async () => {
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(300);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    const base = p.sequence.tracks.find((t) => t.role === "video")!;
    const like = p.sequence.clips.find((c) => c.trackId === base.id)!;
    const tracks = Array.from({ length: 60 }, (_, i): Track => ({ ...base, id: `V${60 - i}`, ref: `V${60 - i}` }));
    const clips = tracks.flatMap((t) => Array.from({ length: 30 }, (_, i): Clip => ({ ...like, id: `${t.id}-${i}`, trackId: t.id, start: i * 100, duration: 90 })));
    act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, tracks, clips, captions: undefined } }, zoom: 16 } as never));
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    const rows = () => [...document.querySelectorAll("[data-track-id]")].map((r) => r.getAttribute("data-track-id"));
    const clip = (id: string) => document.querySelector(`[data-clip-id="${id}"]`);
    expect(rows()).toContain("V60");
    expect(rows()).not.toContain("V1");
    expect(rows().length).toBeLessThan(20);
    expect(clip("V60-0")).not.toBeNull();
    expect(clip("V60-29")).toBeNull();

    // A focused clip stays on the page, so the keyboard keeps its place.
    act(() => (clip("V60-0") as HTMLElement).focus());
    const scroller = document.querySelector<HTMLElement>("[data-timeline-scroller]")!;
    scroller.scrollTop = 60 * 50;
    scroller.scrollLeft = 16 * 1000;
    fireEvent.scroll(scroller);
    expect(rows()).toContain("V1");
    expect(rows()).not.toContain("V40");
    expect(clip("V1-29")).not.toBeNull();
    expect(document.activeElement).toBe(clip("V60-0"));
  });
});
