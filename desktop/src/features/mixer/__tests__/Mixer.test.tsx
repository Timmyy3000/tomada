import { act, configure, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../../timeline/Timeline";
import { cancelPointer, moveTo, pressItem } from "../../../test/itemDrag";
import type { MeterReading } from "../../viewer/mixer";

configure({ reactStrictMode: true });

const meters = vi.hoisted(() => ({ reading: { tracks: new Map(), master: [] } as MeterReading }));
vi.mock("../../viewer/mixer", async (real) => ({ ...(await real<object>()), readMeters: () => meters.reading }));

vi.setConfig({ testTimeout: 30_000 });

/** Animation frames run only when the test flushes them. */
let frames: FrameRequestCallback[] = [];
const flushFrame = () => act(() => frames.splice(0).forEach((cb) => cb(performance.now())));

beforeEach(() => {
  frames = [];
  vi.spyOn(performance, "now").mockImplementation(() => clock);
  meters.reading = { tracks: new Map(), master: [] };
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => frames.push(cb));
  vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(900);
  return () => vi.restoreAllMocks();
});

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

/** Frames for longer than the meters need to hear the film as it is now. */
const settle = () => {
  flushFrame();
  clock += 250;
  flushFrame();
};
let clock = 1000;

const bar = () => screen.getByRole("toolbar", { name: "Audio mixer" });
const track = (id: string) => document.querySelector<HTMLElement>(`[data-track="${id}"]`)!;

describe("the mixer, in the timeline", () => {
  it("is the timeline with wider heads: a level beside each sound, the pictures in one row, and Done puts it all back", async () => {
    const store = await setup();
    const lane = (id: string) => document.querySelector<HTMLElement>(`[data-track-id="${id}"] .lane`);
    expect(lane("t-a1")!.style.left).toBe("76px");
    act(() => store.getState().setMixerOpen(true));
    expect(screen.queryByRole("toolbar", { name: "Timeline tools" })).toBeNull();
    expect(lane("t-a1")!.style.left).toBe("332px");
    // The clips stay beside their levels; the pictures fold, and open again from their row.
    expect(document.querySelector('[data-clip-id="c-music"]')).not.toBeNull();
    expect(lane("t-v1")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Picture, 2 tracks" }));
    expect(lane("t-v1")).not.toBeNull();
    fireEvent.click(within(bar()).getByRole("button", { name: "Done" }));
    expect(store.getState().mixerOpen).toBe(false);
    expect(screen.queryByRole("slider", { name: "Master level" })).toBeNull();
    expect(lane("t-a1")!.style.left).toBe("76px");
  });

  it("shows more sound tracks than fit in slim rows, and no picture row for a film without pictures", async () => {
    const store = await setup();
    const p = store.getState().project!;
    const sound = p.sequence.tracks.find((t) => t.id === "t-a1")!;
    act(() => {
      store.setState({ project: { ...p, sequence: { ...p.sequence, tracks: Array.from({ length: 7 }, (_, i) => ({ ...sound, id: `t-a${i + 1}`, ref: `A${i + 1}` })), clips: p.sequence.clips.filter((c) => c.trackId.startsWith("t-a")) } } });
      store.getState().setMixerOpen(true);
    });
    const row = (n: number) => document.querySelector<HTMLElement>(`[data-track-id="t-a${n}"]`)!;
    expect([row(1).style.height, parseFloat(row(2).style.top) - parseFloat(row(1).style.top)]).toEqual(["30px", 34]);
    expect(bar()).toHaveTextContent("7 tracks");
    expect(screen.queryByRole("button", { name: /^Picture/ })).toBeNull();
  });

  it("lists each sound track with mute (saved) and solo (listening only)", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    expect(within(track("t-a1")).getByText("Audio")).toBeInTheDocument();
    expect(within(track("t-a2")).getByText("Music")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-track]")).toHaveLength(2); // picture tracks have no row

    const mute = within(track("t-a2")).getByRole("button", { name: "Mute Music" });
    await act(async () => fireEvent.click(mute));
    expect(store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!.muted).toBe(true);
    expect(mute).toHaveAttribute("aria-pressed", "true");

    expect(bar()).toHaveTextContent("Music is muted here and in exports.");

    const solo = within(track("t-a1")).getByRole("button", { name: "Solo Audio" });
    await act(async () => fireEvent.click(solo));
    expect(bar()).toHaveTextContent("Playing Audio alone. Exports keep every track.");
    expect(store.getState().project!.sequence.tracks.find((t) => t.id === "t-a1")!.soloed).toBe(true);
    expect(solo).toHaveAttribute("aria-pressed", "true");

    for (const name of ["Audio level", "Music level", "Master level"]) expect(screen.getByRole("slider", { name })).toBeEnabled();
    await act(async () => fireEvent.click(within(bar()).getByRole("button", { name: "Play all" })));
    expect(store.getState().project!.sequence.tracks.some((t) => t.soloed)).toBe(false);
    // Nothing to reset yet.
    expect(within(bar()).getByRole("button", { name: "Reset levels" })).toBeDisabled();
  });

  it("sets a track level when the fader is let go, one undo step, and not while it moves", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const music = () => store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!;
    const fader = screen.getByRole("slider", { name: "Music level" });
    fireEvent.change(fader, { target: { value: "-10" } });
    fireEvent.change(fader, { target: { value: "-6" } });
    expect(music().gainDb ?? 0).toBe(0);
    expect(screen.getByRole("textbox", { name: "Music level in dB" })).toHaveValue("\u22126.0");
    await act(async () => fireEvent.pointerUp(fader));
    expect(music().gainDb).toBe(-6);
    await act(async () => store.getState().undo());
    expect(music().gainDb ?? 0).toBe(0);
  });

  it("drops a fader drag on Escape or blur, and commits on a step key's release only", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const music = () => store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!;
    const fader = screen.getByRole("slider", { name: "Music level" });
    const box = () => screen.getByRole("textbox", { name: "Music level in dB" });
    const outside = vi.fn();
    window.addEventListener("keydown", outside);
    try {
      fireEvent.change(fader, { target: { value: "-10" } });
      fireEvent.keyDown(fader, { key: "Escape" });
      expect(outside).not.toHaveBeenCalled(); // the drag's Escape, not the editor's
      fireEvent.keyUp(fader, { key: "Escape" });
      expect(box()).toHaveValue("0.0");
      fireEvent.change(fader, { target: { value: "-8" } });
      await act(async () => fireEvent.blur(fader));
      expect(box()).toHaveValue("0.0");
      // Some other key let go mid-drag isn't a release.
      fireEvent.change(fader, { target: { value: "-7" } });
      await act(async () => fireEvent.keyUp(fader, { key: "Shift" }));
      expect(music().gainDb ?? 0).toBe(0);
      await act(async () => fireEvent.keyUp(fader, { key: "ArrowLeft" }));
      expect(music().gainDb).toBe(-7);
      // With nothing dragged, Escape is left to the editor.
      fireEvent.keyDown(fader, { key: "Escape" });
      expect(outside).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener("keydown", outside);
    }
  });

  it("shows a solo stored in the engine as stale, and a click clears it", async () => {
    const store = await setup();
    const p = store.getState().project!;
    act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, tracks: p.sequence.tracks.map((t) => (t.id === "t-a1" ? { ...t, storedSolo: true as const } : t)) } } }));
    act(() => store.getState().setMixerOpen(true));
    const solo = within(track("t-a1")).getByRole("button", { name: "Solo Audio" });
    expect(solo).toHaveAttribute("title", "Stored solo, not applied");
    expect(solo).toHaveAttribute("aria-pressed", "false");
    expect(solo).toHaveAttribute("data-stale");
    const edit = vi.spyOn(store.getState(), "edit");
    await act(async () => fireEvent.click(solo));
    expect(edit).toHaveBeenCalledWith({ type: "track", trackId: "t-a1", patch: { soloed: false } }, "Cleared the stored solo on A1", "Clear the stored solo on A1");
  });

  it("sets a typed level on Enter, clamped to the fader; Escape and blur put the shown value back", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const box = screen.getByRole("textbox", { name: "Master level in dB" });
    fireEvent.change(box, { target: { value: "-4.5 dB" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
    expect(store.getState().project!.sequence.masterGainDb).toBe(-4.5);
    expect(box).toHaveValue("\u22124.5");
    fireEvent.change(box, { target: { value: "+40" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
    fireEvent.change(box, { target: { value: "-20" } });
    fireEvent.keyDown(box, { key: "Escape" });
    expect(box).toHaveValue("+12.0");
    fireEvent.change(box, { target: { value: "nonsense" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
    fireEvent.change(box, { target: { value: "-1" } });
    fireEvent.blur(box);
    expect(box).toHaveValue("+12.0");
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
  });

  it("Reset levels puts every track and the master back to 0 dB as one step", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const seq = () => store.getState().project!.sequence;
    await act(async () => store.getState().edit({ type: "batch", ops: [{ type: "track", trackId: "t-a1", patch: { gainDb: -3 } }, { type: "master", gainDb: 2 }] }, "Levels"));
    const reset = within(bar()).getByRole("button", { name: "Reset levels" });
    expect(reset).toBeEnabled();
    await act(async () => fireEvent.click(reset));
    expect(seq().tracks.find((t) => t.id === "t-a1")!.gainDb).toBe(0);
    expect(seq().masterGainDb).toBe(0);
    expect(reset).toBeDisabled();
    await act(async () => store.getState().undo());
    expect(seq().tracks.find((t) => t.id === "t-a1")!.gainDb).toBe(-3);
    expect(seq().masterGainDb).toBe(2);
  });

  it("puts the fader and its meter on one −60…+12 mapping (19H)", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    await act(async () => store.getState().edit({ type: "track", trackId: "t-a2", patch: { gainDb: 6 } }, "Music"));
    meters.reading = { tracks: new Map([["t-a2", 0]]), master: [12, -60] };
    flushFrame();
    const strip = (id: string) => screen.getByRole("slider", { name: id }).parentElement!;
    const level = (el: HTMLElement) => Number(el.style.getPropertyValue("--level"));
    // Unity gain is 5/6 across; +6 dB at 66/72.
    expect(Number(strip("Audio level").style.getPropertyValue("--at"))).toBeCloseTo(5 / 6, 9);
    expect(Number(strip("Music level").style.getPropertyValue("--at"))).toBeCloseTo(66 / 72, 9);
    // The meters read dBFS on the same scale: 0 dBFS under 0 dB, +12 at the end.
    const music = within(track("t-a2")).getByRole("meter");
    expect(music).toHaveAttribute("aria-valuenow", "0");
    expect(level(music)).toBeCloseTo(5 / 6, 9);
    expect(screen.getByRole("meter", { name: "Master meter, left" })).toHaveAttribute("aria-valuemax", "12");
    expect(screen.getByRole("meter", { name: "Master meter, left" })).toHaveAttribute("aria-valuenow", "12");
    expect(within(track("t-a2")).getByRole("textbox", { name: "Music level in dB" })).toHaveValue("+6.0");
  });

  it("meters each track and the mix; a moment that is too loud is named, can be gone to and made to fit", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    expect(screen.getByText("Peak –")).toBeInTheDocument(); // nothing read yet
    meters.reading = { tracks: new Map([["t-a1", -12]]), master: [-6, -4] };
    flushFrame();
    expect(within(track("t-a1")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-12");
    expect(within(track("t-a2")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-60"); // nothing played there
    expect(screen.getByText("Peak \u22124.0")).toBeInTheDocument();
    act(() => {
      store.getState().seek(130);
      store.setState({ playing: true });
    });
    meters.reading = { tracks: new Map([["t-a1", 1]]), master: [1.76, 0.5] };
    settle();
    expect(within(track("t-a1")).getByRole("meter")).toHaveAttribute("data-clipping");
    expect(bar()).toHaveTextContent("Too loud at 0:04.10, by 1.8 dB. It will crackle.");
    // It stays once the level drops.
    meters.reading = { tracks: new Map(), master: [-20, -20] };
    act(() => store.setState({ playing: false, frame: 400 }));
    flushFrame();
    expect(screen.getByRole("button", { name: "Peak +1.8 dBFS. Clear it" })).toBeInTheDocument();
    fireEvent.click(within(bar()).getByRole("button", { name: "Go there" }));
    expect(store.getState().frame).toBe(130);
    await act(async () => fireEvent.click(within(bar()).getByRole("button", { name: "Lower the film to fit" })));
    expect(store.getState().project!.sequence.masterGainDb).toBe(-2);
    expect(bar()).not.toHaveTextContent("Too loud");
  });

  describe("a film that is too loud", () => {
    const loudAt = (db: number) => (meters.reading = { tracks: new Map(), master: [db, db] });
    const lower = () => within(bar()).getByRole("button", { name: "Lower the film to fit" });
    async function playLoud(target: "timeline" | "source" = "timeline") {
      const store = await setup();
      act(() => store.getState().setMixerOpen(true));
      if (target === "source") act(() => store.getState().previewSource("m-music"));
      act(() => store.setState({ playing: true }));
      loudAt(1.76);
      settle();
      return store;
    }

    it("isn't said of a file played from Media, and Go there shows the film again", async () => {
      const store = await playLoud("source");
      expect(store.getState().playTarget).toBe("source");
      expect(bar()).not.toHaveTextContent("Too loud");
      act(() => store.getState().backToTimeline());
      act(() => store.setState({ playing: true, frame: 90 }));
      settle();
      expect(bar()).toHaveTextContent("Too loud at 0:03.00");
      act(() => store.getState().previewSource("m-music"));
      fireEvent.click(within(bar()).getByRole("button", { name: "Go there" }));
      expect(store.getState()).toMatchObject({ playTarget: "timeline", frame: 90 });
    });

    it("is forgotten with any change of the film, and with another project", async () => {
      const store = await playLoud();
      act(() => store.setState({ playing: false }));
      expect(lower()).toBeEnabled();
      await act(async () => void (await store.getState().edit({ type: "master", gainDb: -6 }, "Lower")));
      expect(bar()).not.toHaveTextContent("Too loud");
      act(() => store.setState({ playing: true }));
      settle();
      expect(bar()).toHaveTextContent("Too loud");
      await act(async () => void (await store.getState().openProject("p-launch")));
      act(() => store.getState().setMixerOpen(true));
      expect(screen.queryByText(/Too loud/)).toBeNull();
    });

    it("is lowered once, however fast it is pressed while it plays on, and by what was measured", async () => {
      const store = await playLoud();
      const master = () => store.getState().project!.sequence.masterGainDb ?? 0;
      const edit = vi.spyOn(store.getState().client, "applyEdit");
      const button = lower();
      fireEvent.click(button);
      expect(button).toBeDisabled();
      fireEvent.click(button);
      flushFrame(); // the meters still hold the old sound
      await act(async () => {});
      expect(master()).toBe(-2);
      flushFrame();
      clock += 100;
      flushFrame();
      expect(bar()).not.toHaveTextContent("Too loud");
      expect(edit).toHaveBeenCalledTimes(1);
      // Still too loud once the new level is heard: a new reading, from there.
      loudAt(0.3);
      settle();
      await act(async () => fireEvent.click(lower()));
      expect(master()).toBe(-2.5);
    });

    it("stays when the edit is refused", async () => {
      const store = await playLoud();
      vi.spyOn(store.getState().client, "applyEdit").mockRejectedValue(new Error("no"));
      await act(async () => fireEvent.click(lower()));
      expect(store.getState().project!.sequence.masterGainDb ?? 0).toBe(0);
      expect(bar()).toHaveTextContent("Too loud");
      expect(lower()).toBeEnabled();
    });
  });

  it("a double-click is one edit to 0 dB, and a single one is saved a moment later", async () => {
    const store = await setup();
    await act(async () => void (await store.getState().edit({ type: "track", trackId: "t-a2", patch: { gainDb: -6 } }, "x")));
    act(() => store.getState().setMixerOpen(true));
    const gain = () => store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!.gainDb;
    const fader = screen.getByRole("slider", { name: "Music level" });
    const edit = vi.spyOn(store.getState().client, "applyEdit");
    const click = (v: string) => {
      fireEvent.pointerDown(fader, { clientX: 50 });
      fireEvent.change(fader, { target: { value: v } });
      fireEvent.pointerUp(fader, { clientX: 50 });
    };
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      click("-20");
      click("-20");
      await act(async () => fireEvent.doubleClick(fader));
      await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
      expect(gain()).toBe(0);
      expect(edit).toHaveBeenCalledTimes(1);
      click("-20");
      expect(gain()).toBe(0);
      await act(async () => void (await vi.advanceTimersByTimeAsync(400)));
      expect(gain()).toBe(-20);
      // Closing the mixer saves what still waits.
      click("-10");
      await act(async () => store.getState().setMixerOpen(false));
      expect(gain()).toBe(-10);
    } finally {
      vi.useRealTimers();
    }
  });

  it("unfolds the pictures for a video that is dropped in, and keeps them so until it is let go", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const lane = (id: string) => document.querySelector<HTMLElement>(`[data-track-id="${id}"] .lane`);
    pressItem({ kind: "asset", assetId: "m-beach", label: "beach" });
    moveTo(lane("t-a2")!, 600); // a sound row refuses it
    expect(lane("t-v1")).toBeNull();
    moveTo(screen.getByTestId("timeline-scroller"), 600); // below the rows it finds a place
    expect(lane("t-v1")).not.toBeNull();
    moveTo(lane("t-a2")!, 600);
    expect(lane("t-v1")).not.toBeNull();
    cancelPointer();
    expect(lane("t-v1")).toBeNull();
  });

  it("shows the levels of tracks that have no clips yet", async () => {
    const store = await setup();
    await act(async () => void (await store.getState().edit({ type: "delete", clipIds: store.getState().project!.sequence.clips.map((c) => c.id) }, "x")));
    expect(screen.getByTestId("timeline-empty")).toBeInTheDocument();
    act(() => store.getState().setMixerOpen(true));
    for (const name of ["Audio level", "Music level", "Master level"]) expect(screen.getByRole("slider", { name })).toBeEnabled();
  });

  it("says when the engine mixes the preview, never a track's bar that reads silence", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    meters.reading = { tracks: new Map(), master: [-6, -6], tracksUnavailable: true };
    flushFrame();
    expect(within(track("t-a1")).getByRole("meter")).toHaveAttribute("title", "Not available while the engine mixes the preview");
    expect(screen.getByRole("meter", { name: "Master meter, left" })).toHaveAttribute("aria-valuenow", "-6");
  });

  it("draws nothing of the timeline again for a reading", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const seen = new MutationObserver(() => {});
    seen.observe(document.querySelector("[data-timeline-content]")!, { subtree: true, childList: true, attributes: true });
    for (const db of [-30, -20, -10]) {
      meters.reading = { tracks: new Map([["t-a1", db]]), master: [db, db] };
      flushFrame();
    }
    // Only the meters' own attributes.
    expect(seen.takeRecords().every((r) => (r.target as Element).getAttribute("role") === "meter")).toBe(true);
    seen.disconnect();
  });
});
