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
