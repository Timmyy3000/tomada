import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { TomadaClient } from "../../adapter/client";
import type { EnginePicture } from "../../adapter/engine/engineClient";
import { Viewer } from "../../features/viewer/Viewer";
import { createEditorStore, StoreContext } from "../../state/store";
import type { LiveTransport } from "../engine";
import { MadeUpEngine } from "../madeUp";
import { setMirror } from "../mirror";
import { reloadPreviewQuality } from "../quality";
import { reloadLivePreview, setLivePreview } from "../setting";

const gl = new Proxy({}, { get: (_, p: string) => (p === "getProgramParameter" ? () => true : /^[A-Z_0-9]+$/.test(p) ? 1 : () => ({})) });
beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(gl as never);
  // jsdom lays nothing out: the picture's frame is 640 by 360.
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(640);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(360);
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} unobserve() {} });
});
afterEach(() => {
  localStorage.removeItem("tomada.livePreview");
  reloadLivePreview();
  localStorage.removeItem("tomada.previewQuality");
  reloadPreviewQuality();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function shown(more: Partial<TomadaClient> = {}) {
  const lines: { do: string; id: number; frame: number; revision: number }[] = [];
  const ring = new MadeUpEngine(1920, 1080);
  let hear: (line: string) => void = () => {};
  let exit: () => void = () => {};
  const close = vi.fn();
  const engine: LiveTransport = {
    send: (line) => void lines.push(JSON.parse(line)),
    onLine: (cb) => (hear = cb),
    onExit: (cb) => (exit = () => cb(1, "")),
    close,
    open: async (id) => {
      queueMicrotask(() => hear(JSON.stringify({ id, opened: { frames: 300, frame_rate: "30" } })));
      return ring.memory;
    },
  };
  const start = vi.fn(async () => engine);
  const client: TomadaClient = Object.assign(new FixtureClient(), { liveEngine: start, livePicture: () => ({ project: "a.toma", revision: 1 }), ...more });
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
    start,
    close,
    canvas: () => container.querySelector("canvas[data-live]"),
    exit: () => exit(),
    still: () => container.querySelector("img[src^=still]"),
    under: () => container.querySelector("[data-under]"),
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

it("is put away at once when it is turned off, and taken up again when it is turned on", async () => {
  const v = await shown();
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => setLivePreview(false));
  expect(v.canvas()).toBeNull();
  expect(v.close).toHaveBeenCalled();
  // The viewer's own picture, as without a live engine.
  expect(v.footage().length).toBeGreaterThan(0);
  const started = v.start.mock.calls.length;
  act(() => setLivePreview(true));
  await vi.waitFor(() => expect(v.start.mock.calls.length).toBe(started + 1));
  expect(v.live()).toBe("off");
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

it("keeps the live picture until the engine's own frame has loaded, and never shows one from before it", async () => {
  // Words over all of it: only the engine can draw it.
  let asked: { frame: number; done: (src: string) => void }[] = [];
  const picture: EnginePicture = {
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] }, layers: [{ id: "t", kind: "text", text: "Words" }] },
    fps: { n: 30n, d: 1n },
    frame: (frame) => new Promise((done) => void asked.push({ frame, done })),
    stretch: (_from, _to, _key, signal) => new Promise((_done, stopped) => signal.addEventListener("abort", () => stopped(new Error("cancelled")))),
    drawn: async () => new Map(),
    room: async () => ({ removed: [], fits: true }),
    prune: async () => {},
  };
  const v = await shown({ enginePicture: () => picture });
  // The film opens on a still, before there is a live picture.
  await vi.waitFor(() => expect(asked).toHaveLength(1));
  asked[0]!.done("still-first.png");
  await vi.waitFor(() => expect(v.still()).toBeTruthy());
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => v.store.getState().seek(40));
  await vi.waitFor(() => expect(v.lines.at(-1)).toMatchObject({ frame: 40 }));
  v.draw(40);
  asked = [];
  act(() => v.exit());
  // Not the still of the film's opening, nor the footage without its words, nor black.
  expect(v.still()).toBeNull();
  expect(v.footage()).toEqual([]);
  expect(v.live()).toBe("under");
  await vi.waitFor(() => expect(asked.at(-1)?.frame).toBe(40));
  asked.at(-1)!.done("still-now.png");
  await vi.waitFor(() => expect(v.still()?.getAttribute("src")).toMatch(/^still-now/));
  // It is there, but not loaded.
  expect(v.live()).toBe("under");
  fireEvent.load(v.still()!);
  expect(v.live()).toBe("off");
});

it("stays behind while playing over a part the engine can't draw either: never black", async () => {
  const stretch = vi.fn<EnginePicture["stretch"]>(async () => Promise.reject(new Error("can't be drawn")));
  const picture: EnginePicture = {
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [] }, layers: [{ id: "t", kind: "text", text: "Words" }] },
    fps: { n: 30n, d: 1n },
    frame: async (frame) => `still-${frame}.png`,
    stretch,
    drawn: async () => new Map(),
    room: async () => ({ removed: [], fits: true }),
    prune: async () => {},
  };
  const v = await shown({ enginePicture: () => picture });
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => v.store.setState({ playing: true }));
  await vi.waitFor(() => expect(v.lines.at(-1)!.do).toBe("play"));
  act(() => v.exit());
  await vi.waitFor(() => expect(stretch).toHaveBeenCalled());
  await act(async () => void (await new Promise((r) => setTimeout(r, 50))));
  expect(v.footage()).toEqual([]);
  expect(v.live()).toBe("under");
});

it("stays behind an image until that has loaded", async () => {
  const v = await shown();
  act(() =>
    v.store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => (m.kind === "video" ? { ...m, kind: "image" as const, url: "picture.png" } : m)) } })),
  );
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => v.exit());
  const image = document.querySelector<HTMLImageElement>('img[src="picture.png"]')!;
  expect(image).toBeTruthy();
  expect(v.live()).toBe("under");
  fireEvent.load(image);
  // Like a video, it is given a moment to be on screen.
  await vi.waitFor(() => expect(v.live()).toBe("off"));
});

it("hands each live picture to a mirror as it is drawn, and a mirror that comes late the one on screen", async () => {
  const v = await shown();
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  const take = vi.fn();
  const stop = setMirror(take);
  // Paused, and nothing new comes from the engine.
  await vi.waitFor(() => expect(take).toHaveBeenCalledTimes(1));
  expect(take).toHaveBeenCalledWith(v.canvas());
  act(() => v.store.getState().seek(40));
  await vi.waitFor(() => expect(v.lines.at(-1)).toMatchObject({ do: "show", frame: 40 }));
  v.draw(40);
  await vi.waitFor(() => expect(take).toHaveBeenCalledTimes(2));
  stop();
  act(() => v.store.getState().seek(50));
  await vi.waitFor(() => expect(v.lines.at(-1)).toMatchObject({ frame: 50 }));
  v.draw(50);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  expect(take).toHaveBeenCalledTimes(2);
  // One engine for both.
  expect(v.start).toHaveBeenCalledTimes(1);
});

it("plays at the quality that is picked beside the controls, and keeps the choice", async () => {
  const v = await shown();
  v.draw(v.lines.at(-1)!.frame);
  await vi.waitFor(() => expect(v.live()).toBe("covers"));
  act(() => v.store.setState({ playing: true }));
  await vi.waitFor(() => expect(v.lines.at(-1)!.do).toBe("play"));
  expect(v.lines.at(-1)).not.toHaveProperty("quality");
  fireEvent.click(screen.getByRole("button", { name: "Preview quality: Auto" }));
  expect(screen.getAllByRole("menuitemradio").map((i) => i.textContent)).toEqual(["Auto", "Full", "Half", "Quarter"]);
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Half" }));
  await vi.waitFor(() => expect(v.lines.at(-1)).toMatchObject({ do: "play", quality: 0.5, width: 640, height: 360 }));
  // The picture on screen stays until the next is there, and the film goes on.
  expect(v.live()).toBe("covers");
  expect(v.store.getState().playing).toBe(true);
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("button", { name: "Preview quality: Half" })).toHaveFocus();
  expect(localStorage.getItem("tomada.previewQuality")).toBe("half");
  expect(screen.getByRole("button", { name: "Preview quality: Half" })).toBeInTheDocument();
  // There is nothing to pick where the live preview draws nothing.
  act(() => setLivePreview(false));
  expect(screen.queryByRole("button", { name: /Preview quality/ })).toBeNull();
});
