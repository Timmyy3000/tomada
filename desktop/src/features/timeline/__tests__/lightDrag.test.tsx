import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { layersOf } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";

/** How often a layer row and a track's header are drawn. */
const drawn = vi.hoisted(() => ({ layers: 0, headers: 0 }));
vi.mock("../viewport", async (real) => {
  const m = await real<typeof import("../viewport")>();
  return { ...m, inView: (...a: Parameters<typeof m.inView>) => ((drawn.layers += (a[0][0] as { layers?: unknown } | undefined)?.layers ? 1 : 0), m.inView(...a)) };
});
vi.mock("../../keyframes/KeyLanes", async (real) => ({ ...(await real<object>()), KeyLanesToggle: () => (drawn.headers++, null) }));
const { Timeline } = await import("../Timeline");

afterEach(() => vi.restoreAllMocks());

it("draws no layer row and no track header again while a clip is dragged over its own row", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  store.setState({ project: { ...p, sequence: { ...p.sequence, layers: layersOf([{ id: "title-1", kind: "text", text: "Hi", x: 0, y: 0, start: "1", duration: "2" }], { n: 30n, d: 1n }, 900) } } });
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  expect([drawn.layers, drawn.headers].every((n) => n > 0)).toBe(true);
  const clip = document.querySelector<HTMLElement>("[data-clip-id]")!;
  const left = () => document.querySelector<HTMLElement>(`[data-clip-id="${clip.dataset.clipId}"]`)!.style.left;
  fireEvent.pointerDown(clip, { button: 0, clientX: 300, clientY: 100 });
  fireEvent.pointerMove(window, { clientX: 310, clientY: 100 });
  const before = left();
  Object.assign(drawn, { layers: 0, headers: 0 });
  for (let x = 320; x <= 400; x += 10) fireEvent.pointerMove(window, { clientX: x, clientY: 100 });
  expect(left()).not.toBe(before);
  expect(drawn).toEqual({ layers: 0, headers: 0 });
  await act(async () => void fireEvent.keyDown(window, { key: "Escape" }));
});
