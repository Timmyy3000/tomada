import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { TomadaClient } from "../../adapter/client";
import { Viewer } from "../../features/viewer/Viewer";
import { createEditorStore, StoreContext } from "../../state/store";
import type { LiveTransport } from "../engine";
import { MadeUpEngine } from "../madeUp";

const gl = new Proxy({}, { get: (_, p: string) => (p === "getProgramParameter" ? () => true : /^[A-Z_0-9]+$/.test(p) ? 1 : () => ({})) });
beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(gl as never);
  // jsdom lays nothing out: the picture's frame is 640 by 360.
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(640);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(360);
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} unobserve() {} });
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function shown() {
  const lines: { do: string; id: number; frame: number; revision: number }[] = [];
  const ring = new MadeUpEngine(1920, 1080);
  let hear: (line: string) => void = () => {};
  let exit: () => void = () => {};
  const engine: LiveTransport = {
    send: (line) => void lines.push(JSON.parse(line)),
    onLine: (cb) => (hear = cb),
    onExit: (cb) => (exit = () => cb(1, "")),
    close: () => {},
    open: async (id) => {
      queueMicrotask(() => hear(JSON.stringify({ id, opened: { frames: 300, frame_rate: "30" } })));
      return ring.memory;
    },
  };
  const start = vi.fn(async () => engine);
  const client: TomadaClient = Object.assign(new FixtureClient(), { liveEngine: start, livePicture: () => ({ project: "a.toma", revision: 1 }) });
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const { container } = render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  await vi.waitFor(() => expect(lines.at(-1)?.do).toBe("show"));
  return {
    store,
    lines,
    exit: () => exit(),
    draw: (frame: number) => ring.put({ request: lines.at(-1)!.id, frame, revision: 1, width: 2, height: 2, part: 1, ready: 0, heard: 0 }, new Uint8Array(16)),
    live: () => container.querySelector("canvas[data-live]")!.getAttribute("data-live"),
    footage: () => [...container.querySelectorAll("video")].filter((v) => v.getAttribute("src") && v.style.opacity !== "0"),
  };
}

it("draws the viewer's own picture until the live one is there, and then only that", async () => {
  const v = await shown();
  expect(v.live()).toBe("off");
  expect(v.footage().length).toBeGreaterThan(0);
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  expect(v.footage()).toEqual([]);
  // Another place: the picture stays, and nothing says that it waits.
  act(() => v.store.getState().seek(40));
  await vi.waitFor(() => expect(v.lines.at(-1)).toMatchObject({ do: "show", frame: 40 }));
  expect(v.live()).toBe("covers");
  act(() => v.store.setState({ playing: true }));
  await vi.waitFor(() => expect(v.lines.at(-1)!.do).toBe("play"));
  expect(v.live()).toBe("covers");
  expect(screen.queryByText("Preparing preview…")).toBeNull();
});

it("goes on with its own picture when the engine stops, the last live one behind it", async () => {
  const v = await shown();
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => v.exit());
  expect(v.live()).toBe("under");
  expect(v.footage().length).toBeGreaterThan(0);
  expect(screen.queryByRole("alert")).toBeNull();
});
