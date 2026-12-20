import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { DND_ASSET } from "../../../domain/dnd";
import type { MediaAsset } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { MediaPanel } from "../MediaPanel";
import { ToolRail } from "../ToolRail";
import { ROW_PITCH, rowRange } from "../useRowWindow";

const COUNT = 500;
const VIEWPORT = 10 * ROW_PITCH;
let store: ReturnType<typeof createEditorStore>;

// jsdom has no layout: give the media listbox a 10-row viewport.
const desc = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight")!;
beforeAll(() => {
  Object.defineProperty(Element.prototype, "clientHeight", {
    configurable: true,
    get(this: Element) {
      return this.getAttribute("role") === "listbox" ? VIEWPORT : 0;
    },
  });
});
afterAll(() => Object.defineProperty(Element.prototype, "clientHeight", desc));

const many = (): MediaAsset[] =>
  Array.from({ length: COUNT }, (_, i) => ({
    id: `m-${i}`,
    name: `clip-${String(i).padStart(3, "0")}.mp4`,
    kind: "video",
    duration: 30,
    hasAudio: false,
    status: "ready",
    addedAt: i,
  }));

beforeEach(async () => {
  store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  store.setState((s) => ({ project: { ...s.project!, media: many() } }));
  render(
    <StoreContext.Provider value={store}>
      <ToolRail />
      <MediaPanel />
    </StoreContext.Provider>,
  );
});

const list = () => screen.getByRole("listbox");
const drawnIds = () => screen.getAllByRole("option").map((o) => o.getAttribute("data-asset-id"));

describe("rowRange", () => {
  it("covers the viewport plus overscan, clamped to the list", () => {
    expect(rowRange(0, 580, 500)).toEqual([0, 18]);
    expect(rowRange(58 * 100, 580, 500)).toEqual([92, 118]);
    expect(rowRange(58 * 495, 580, 500)).toEqual([487, 500]);
    expect(rowRange(0, 580, 3)).toEqual([0, 3]);
  });
});

describe("virtualised Media list", () => {
  it("draws only the rows near the viewport, with the full size announced", () => {
    const drawn = drawnIds();
    expect(drawn.length).toBeLessThan(30);
    expect(drawn[0]).toBe("m-0");
    const first = screen.getAllByRole("option")[0]!;
    expect(first).toHaveAttribute("aria-setsize", String(COUNT));
    expect(first).toHaveAttribute("aria-posinset", "1");
    // The list is as tall as every row, so the scrollbar is honest.
    expect((list().firstElementChild as HTMLElement).style.height).toBe(`${COUNT * ROW_PITCH - 2}px`);
  });

  it("draws the rows under a new scroll position", () => {
    act(() => {
      list().scrollTop = ROW_PITCH * 250;
      fireEvent.scroll(list());
    });
    const drawn = drawnIds();
    expect(drawn).toContain("m-250");
    expect(drawn).not.toContain("m-100");
    const row = screen.getByRole("option", { name: /clip-250/ });
    expect(row.style.top).toBe(`${250 * ROW_PITCH}px`);
  });

  it("keyboard: End jumps to the last row, focuses it and scrolls it into view; arrows keep going", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("option", { name: /clip-000/ }));
    await user.keyboard("{End}");
    expect(store.getState().selectedAssetId).toBe("m-499");
    expect(document.activeElement).toHaveAttribute("data-asset-id", "m-499");
    expect(list().scrollTop).toBe(COUNT * ROW_PITCH - 2 - VIEWPORT);
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement).toHaveAttribute("data-asset-id", "m-498");
    await user.keyboard("{Home}");
    expect(document.activeElement).toHaveAttribute("data-asset-id", "m-0");
    expect(list().scrollTop).toBe(0);
  });

  it("keeps the selected row reachable by Tab even when it's scrolled far away", async () => {
    const user = userEvent.setup();
    await user.click(screen.getByRole("option", { name: /clip-003/ }));
    act(() => {
      list().scrollTop = ROW_PITCH * 300;
      fireEvent.scroll(list());
    });
    const stops = screen.getAllByRole("option").filter((o) => o.tabIndex === 0);
    expect(stops.map((o) => o.getAttribute("data-asset-id"))).toEqual(["m-3"]);
  });

  it("draws a clip picked elsewhere (linked selection) at its offset and scrolls it into view", () => {
    const scrolled = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled(this.getAttribute("data-asset-id"));
    };
    try {
      act(() => store.getState().selectAsset("m-321"));
      expect(drawnIds()).toContain("m-321");
      expect(screen.getByRole("option", { name: /clip-321/ }).style.top).toBe(`${321 * ROW_PITCH}px`);
      expect(scrolled).toHaveBeenCalledWith("m-321");
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  it("drawn rows still drag their asset to the timeline", () => {
    act(() => {
      list().scrollTop = ROW_PITCH * 400;
      fireEvent.scroll(list());
    });
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), effectAllowed: "", types: [] };
    fireEvent.dragStart(screen.getByRole("option", { name: /clip-405/ }), { dataTransfer });
    expect(JSON.parse(data.get(DND_ASSET)!)).toEqual({ assetId: "m-405" });
  });
});
