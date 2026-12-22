import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { MediaPanel } from "../MediaPanel";

afterEach(() => vi.restoreAllMocks());

it("puts only the files in view on the page, and goes to one far away when it is picked", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  const media = Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: i }));
  store.setState({ project: { ...p, media } });
  render(
    <StoreContext.Provider value={store}>
      <MediaPanel />
    </StoreContext.Provider>,
  );
  const shown = () => screen.getAllByRole("option").map((o) => Number(o.getAttribute("aria-posinset")) - 1);
  expect(shown()[0]).toBe(0);
  expect(shown().length).toBeLessThan(60);
  expect(screen.getAllByRole("option")[0]).toHaveAttribute("aria-setsize", "1000");
  // One, and only one, is in the Tab order wherever the list is.
  const stops = () => screen.getAllByRole("option").filter((o) => o.tabIndex === 0);
  expect(stops()).toHaveLength(1);

  act(() => store.getState().selectAsset("m700"));
  expect(shown()).toContain(700);
  expect(shown()).not.toContain(0);
  expect(stops()[0]).toHaveAttribute("data-asset-id", "m700");

  act(() => stops()[0]!.focus());
  fireEvent.keyDown(document.activeElement!, { key: "End" });
  expect(document.activeElement).toHaveAttribute("data-asset-id", "m999");
});

it("settles wherever the list is scrolled to, with rows of any height, and always covers what is in view", async () => {
  // Rows as a browser lays them out: names on one line or several, so heights differ a lot from the average.
  const rowHeight = (r: number) => (r % 9 === 0 ? 420 : r % 4 === 0 ? 40 : 90);
  const tops = [0];
  for (let r = 0; r < 400; r++) tops.push(tops[r]! + rowHeight(r));
  const row = (el: Element) => Math.floor((Number(el.getAttribute("aria-posinset")) - 1) / 3);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    if (!this.dataset.assetId) return 0;
    // Under the room kept for the rows before it, whatever that was taken to be.
    const first = this.parentElement!.querySelector("[data-asset-id]")!;
    const before = parseFloat((first.previousElementSibling as HTMLElement | null)?.style.height || "0");
    return before + tops[row(this)]! - tops[row(first)]!;
  });
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  store.setState({ project: { ...p, media: Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: i })) } });
  render(
    <StoreContext.Provider value={store}>
      <MediaPanel />
    </StoreContext.Provider>,
  );
  const list = screen.getByRole("listbox");
  for (const at of [...Array.from({ length: 150 }, (_, i) => i * 173), 9000, 200, 20000, 0]) {
    list.scrollTop = at;
    fireEvent.scroll(list);
    const drawn = screen.getAllByRole("option");
    const [first, last] = [drawn[0]!, drawn.at(-1)!];
    if (row(first) > 0) expect([at, first.offsetTop <= at]).toEqual([at, true]);
    if (row(last) < 333) expect([at, last.offsetTop + rowHeight(row(last)) >= at + 400]).toEqual([at, true]);
  }
});

it("doesn't go round in circles where drawing a row more moves the list by less than a pixel", async () => {
  // As a browser does: it keeps what is in view in place, and the room kept for rows not drawn is off by a fraction.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  const first = (list: Element) => Math.floor((Number(list.querySelector("[data-asset-id]")?.getAttribute("aria-posinset") ?? 1) - 1) / 3);
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    return this.dataset.assetId ? Math.floor((Number(this.getAttribute("aria-posinset")) - 1) / 3) * 100 : 0;
  });
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  store.setState({ project: { ...p, media: Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: i })) } });
  render(
    <StoreContext.Provider value={store}>
      <MediaPanel />
    </StoreContext.Provider>,
  );
  const list = screen.getByRole("listbox");
  let at = 0;
  let reads = 0;
  Object.defineProperty(list, "scrollTop", { configurable: true, get: () => (reads++, at === 0 ? 0 : at + (first(list) === at / 100 - 4 ? -0.4 : 0.4)), set: (v: number) => (at = v) });
  at = 5000;
  fireEvent.scroll(list);
  const drawn = first(list);
  expect(drawn).toBeLessThanOrEqual(49);
  // The browser says it moved, again and again: nothing more is drawn for it.
  for (let i = 0; i < 5; i++) {
    fireEvent.scroll(list);
    expect(first(list)).toBe(drawn);
  }
  expect(reads).toBeLessThan(100);
});
