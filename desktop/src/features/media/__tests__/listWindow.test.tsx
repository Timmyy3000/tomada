import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { useHeaderSlots } from "../../../app/layout/headerSlots";
import { createEditorStore, StoreContext } from "../../../state/store";
import { MediaPanel } from "../MediaPanel";

afterEach(() => vi.restoreAllMocks());

it("puts only the files in view on the page, and goes to one far away when it is picked", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  const media = Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: -i }));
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
  store.setState({ project: { ...p, media: Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: -i })) } });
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
  store.setState({ project: { ...p, media: Array.from({ length: 1000 }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: -i })) } });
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

describe("a long list that changes under the person", () => {
  /** As a browser lays it out: rows of uneven height, by view and width, below the room kept for those not drawn. */
  const layout = (width: () => number) => {
    const columnsOf = (list: Element) => (list.getAttribute("data-view") === "grid" ? Number(/repeat\((\d+)/.exec((list as HTMLElement).style.gridTemplateColumns)?.[1] ?? 1) : 1);
    const height = (list: Element, r: number) => (columnsOf(list) === 1 ? (r % 5 ? 44 : 62) : Math.round(width() / columnsOf(list)) + (r % 4 ? 20 : 60));
    const indexOf = (el: Element) => Number(el.getAttribute("aria-posinset")) - 1;
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(500);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(width);
    vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
      if (!this.dataset.assetId) return 0;
      const list = this.parentElement!;
      const c = columnsOf(list);
      const first = list.querySelector("[data-asset-id]")!;
      let y = parseFloat((first.previousElementSibling as HTMLElement | null)?.style.height || "0");
      for (let r = Math.floor(indexOf(first) / c); r < Math.floor(indexOf(this) / c); r++) y += height(list, r);
      return y;
    });
    const list = () => screen.getByRole("listbox");
    const items = () => screen.getAllByRole("option");
    return {
      list,
      /** The first file in view, and whether the files drawn fill the view. */
      seen: () => {
        const [at, c] = [list().scrollTop, columnsOf(list())];
        const bottom = (el: HTMLElement) => el.offsetTop + height(list(), Math.floor(indexOf(el) / c));
        const all = items();
        return { first: indexOf(all.find((el) => bottom(el) > at) ?? all.at(-1)!), full: all[0]!.offsetTop <= at && (all.at(-1)!.getAttribute("aria-setsize") === all.at(-1)!.getAttribute("aria-posinset") || bottom(all.at(-1)!) >= at + 500), drawn: all.length };
      },
    };
  };
  const resizes: (() => void)[] = [];
  const start = async (view: "grid" | "list", files = 1000) => {
    let width = 340;
    vi.stubGlobal("ResizeObserver", class {
      constructor(private readonly cb: () => void) {}
      observe() { resizes.push(this.cb); }
      unobserve() {}
      disconnect() { resizes.splice(0, resizes.length, ...resizes.filter((f) => f !== this.cb)); }
    });
    const page = layout(() => width);
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    store.setState({ project: { ...p, media: Array.from({ length: files }, (_, i) => ({ ...p.media[0]!, id: `m${i}`, name: `file ${i}.mp4`, addedAt: -i })) } });
    // Where Media's Import and view buttons go when it is docked.
    useHeaderSlots.setState({ slots: { media: document.body.appendChild(document.createElement("div")) } });
    render(
      <StoreContext.Provider value={store}>
        <MediaPanel docked />
      </StoreContext.Provider>,
    );
    const toggle = (to: string) => fireEvent.click(screen.getByRole("button", { name: `Show as ${to}` }));
    if (page.list().getAttribute("data-view") !== view) toggle(view);
    const scroll = (y: number) => ((page.list().scrollTop = y), fireEvent.scroll(page.list()));
    return { ...page, store, toggle, scroll, resize: (w: number) => act(() => ((width = w), [...resizes].forEach((f) => f()))) };
  };
  afterEach(() => (useHeaderSlots.getState().slots.media?.remove(), useHeaderSlots.setState({ slots: {} }), vi.unstubAllGlobals(), localStorage.clear(), resizes.splice(0)));

  for (const view of ["grid", "list"] as const)
    it(`follows the ${view} after a visit to Effects, and an edit after it draws no more than it needs`, async () => {
      const { store, seen, scroll } = await start(view);
      scroll(9000);
      const was = seen();
      expect(was).toMatchObject({ full: true });
      expect(was.first).toBeGreaterThan(50);
      for (const tool of ["effects", "captions"] as const) {
        act(() => store.setState({ railTool: tool }));
        expect(screen.queryByRole("listbox")).toBeNull();
        act(() => store.setState({ railTool: "media" }));
        expect(seen()).toEqual({ ...was, drawn: expect.any(Number) });
      }
      for (const y of [14000, 300, 21000]) {
        scroll(y);
        act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence } } })));
        expect([y, seen().full, seen().drawn < 90]).toEqual([y, true, true]);
      }
    });

  for (const view of ["grid", "list"] as const)
    for (const files of [40, 299, 1000])
      it(`has the first and the last of ${files} files in a ${view} once a wheel has gone to the ends`, { timeout: 20_000 }, async () => {
        const { list, seen, scroll } = await start(view, files);
        const drawn = () => screen.getAllByRole("option").map((o) => Number(o.getAttribute("aria-posinset")));
        const last = () => screen.getAllByRole("option").at(-1)!;
        // Wheel steps near the ends, where it matters; far from them, a few long ones.
        for (let y = 0; !drawn().includes(files) && y < 200_000; ) {
          scroll((y += drawn().at(-1)! < files - 30 ? 1500 : 97));
          expect([y, seen().full]).toEqual([y, true]);
        }
        // As far as it goes: the end of the last file at the bottom.
        expect(drawn()).toContain(files);
        for (let y = Math.max(0, last().offsetTop - 400); y > 0; ) {
          scroll((y = Math.max(0, y - (drawn()[0]! > 30 ? 1500 : 97))));
          expect([y, seen().full]).toEqual([y, true]);
        }
        expect(drawn()[0]).toBe(1);
        // Nothing but files above the first.
        expect(list().querySelector("[data-asset-id]")!.previousElementSibling).toBeNull();
      });

  it("keeps the file at the top where it is through another view and another width", async () => {
    const { seen, scroll, toggle, resize } = await start("grid");
    scroll(30000);
    const { first } = seen();
    expect(first).toBeGreaterThan(200);
    // Its row starts with it, or a file or two before.
    const near = () => expect([seen().full, first - seen().first >= 0 && first - seen().first < 4]).toEqual([true, true]);
    toggle("list");
    near();
    toggle("grid");
    near();
    for (const w of [345, 420, 560, 300, 341]) {
      resize(w);
      near();
    }
  });
});
