import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { EditorShell } from "../../../app/EditorShell";
import { createEditorStore, StoreContext } from "../../../state/store";
import type { MeterReading } from "../../viewer/mixer";

const meters = vi.hoisted(() => ({ reading: { tracks: new Map(), master: [] } as MeterReading }));
vi.mock("../../viewer/mixer", async (real) => ({ ...(await real<object>()), readMeters: () => meters.reading }));

vi.setConfig({ testTimeout: 30_000 });

/** Animation frames run only when the test flushes them. */
let frames: FrameRequestCallback[] = [];
const flushFrame = () => act(() => frames.splice(0).forEach((cb) => cb(performance.now())));

beforeEach(() => {
  frames = [];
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
      <EditorShell />
    </StoreContext.Provider>,
  );
  return store;
}

const mixer = () => screen.getByRole("region", { name: "Audio mixer" });
const track = (id: string) => mixer().querySelector<HTMLElement>(`[data-track="${id}"]`)!;

describe("Audio mixer (group 19)", () => {
  it("takes over the right column from the toolbar and gives it back, panels kept as they were", async () => {
    const store = await setup();
    const panels = document.querySelector("[data-dock-column=right]")!.parentElement!;
    fireEvent.click(within(screen.getByRole("toolbar", { name: "Timeline tools" })).getByRole("button", { name: "Mixer" }));
    expect(store.getState().mixerOpen).toBe(true);
    expect(mixer()).toBeInTheDocument();
    expect(panels).not.toBeVisible();
    fireEvent.click(within(mixer()).getByRole("button", { name: "Back to panels" }));
    expect(screen.queryByRole("region", { name: "Audio mixer" })).toBeNull();
    expect(document.querySelector("[data-dock-column=right]")!.parentElement).toBe(panels); // never remounted
    expect(panels).toBeVisible();
  });

  it("lists each sound track with mute (saved) and solo (listening only)", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    expect(within(track("t-a1")).getByText("Audio")).toBeInTheDocument();
    expect(within(track("t-a2")).getByText("Music")).toBeInTheDocument();
    expect(mixer().querySelectorAll("[data-track]")).toHaveLength(2); // picture tracks have no row

    const mute = within(track("t-a2")).getByRole("button", { name: "Mute Music" });
    await act(async () => fireEvent.click(mute));
    expect(store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!.muted).toBe(true);
    expect(mute).toHaveAttribute("aria-pressed", "true");

    const solo = within(track("t-a1")).getByRole("button", { name: "Solo Audio" });
    await act(async () => fireEvent.click(solo));
    expect(store.getState().project!.sequence.tracks.find((t) => t.id === "t-a1")!.soloed).toBe(true);
    expect(solo).toHaveAttribute("aria-pressed", "true");

    for (const name of ["Audio level", "Music level", "Master level"]) expect(screen.getByRole("slider", { name })).toBeEnabled();
    // Nothing to reset yet.
    expect(within(mixer()).getByRole("button", { name: "Reset levels" })).toBeDisabled();
  });

  it("sets a track level when the fader is let go, one undo step, and not while it moves", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const music = () => store.getState().project!.sequence.tracks.find((t) => t.id === "t-a2")!;
    const fader = screen.getByRole("slider", { name: "Music level" });
    fireEvent.change(fader, { target: { value: "-10" } });
    fireEvent.change(fader, { target: { value: "-6" } });
    expect(music().gainDb ?? 0).toBe(0);
    expect(screen.getByRole("textbox", { name: "Music level in dB" })).toHaveValue("-6");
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
      expect(box()).toHaveValue("0");
      fireEvent.change(fader, { target: { value: "-8" } });
      await act(async () => fireEvent.blur(fader));
      expect(box()).toHaveValue("0");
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
    expect(box).toHaveValue("-4.5");
    fireEvent.change(box, { target: { value: "+40" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
    fireEvent.change(box, { target: { value: "-20" } });
    fireEvent.keyDown(box, { key: "Escape" });
    expect(box).toHaveValue("+12");
    fireEvent.change(box, { target: { value: "nonsense" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
    fireEvent.change(box, { target: { value: "-1" } });
    fireEvent.blur(box);
    expect(box).toHaveValue("+12");
    expect(store.getState().project!.sequence.masterGainDb).toBe(12);
  });

  it("Reset levels puts every track and the master back to 0 dB as one step", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    const seq = () => store.getState().project!.sequence;
    await act(async () => store.getState().edit({ type: "batch", ops: [{ type: "track", trackId: "t-a1", patch: { gainDb: -3 } }, { type: "master", gainDb: 2 }] }, "Levels"));
    const reset = within(mixer()).getByRole("button", { name: "Reset levels" });
    expect(reset).toBeEnabled();
    await act(async () => fireEvent.click(reset));
    expect(seq().tracks.find((t) => t.id === "t-a1")!.gainDb).toBe(0);
    expect(seq().masterGainDb).toBe(0);
    expect(reset).toBeDisabled();
    await act(async () => store.getState().undo());
    expect(seq().tracks.find((t) => t.id === "t-a1")!.gainDb).toBe(-3);
    expect(seq().masterGainDb).toBe(2);
  });

  it("puts the fader, meters, 0 guide and scale on one −60…+12 mapping (19H)", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    await act(async () => store.getState().edit({ type: "track", trackId: "t-a2", patch: { gainDb: 6 } }, "Music"));
    meters.reading = { tracks: new Map([["t-a2", 0]]), master: [12, -60] };
    flushFrame();
    const strip = (id: string) => screen.getByRole("slider", { name: id }).parentElement!;
    // Unity gain sits at the 0 guide, 5/6 across; +6 dB at 66/72.
    expect(Number(strip("Audio level").style.getPropertyValue("--at"))).toBeCloseTo(5 / 6, 9);
    expect(Number(strip("Music level").style.getPropertyValue("--at"))).toBeCloseTo(66 / 72, 9);
    const labels = [...strip("Music level").querySelectorAll<HTMLElement>("[aria-hidden] > span")].map((e) => `${e.textContent}@${parseFloat(e.style.left).toFixed(2)}`);
    expect(labels).toEqual(["\u221260@0.00", "\u221248@16.67", "\u221236@33.33", "\u221224@50.00", "\u221212@66.67", "0@83.33", "+12@100.00"]);
    // The meters read dBFS on the same scale: 0 dBFS at the guide, +12 at the end.
    expect(within(track("t-a2")).getByRole("meter")).toHaveAttribute("aria-valuenow", "0");
    expect(screen.getByRole("meter", { name: "Master meter, left" })).toHaveAttribute("aria-valuemax", "12");
    expect(screen.getByRole("meter", { name: "Master meter, left" })).toHaveAttribute("aria-valuenow", "12");
    // The level box sits in the strip's header, before mute and solo.
    const head = within(track("t-a2")).getByRole("button", { name: "Mute Music" }).parentElement!;
    expect(within(head).getByRole("textbox", { name: "Music level in dB" })).toHaveValue("+6");
  });

  it("meters each track and the mix, and says when the mix clips", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    expect(within(mixer()).getByText("–")).toBeInTheDocument(); // nothing read yet
    meters.reading = { tracks: new Map([["t-a1", -12]]), master: [-6, -4] };
    flushFrame();
    expect(within(track("t-a1")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-12");
    expect(within(track("t-a2")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-60"); // nothing played there
    expect(within(mixer()).getByText("\u22124.0 dBFS")).toBeInTheDocument();
    expect(within(mixer()).queryByText("Clipping")).toBeNull();
    meters.reading = { tracks: new Map([["t-a1", 1]]), master: [1, 0.5] };
    flushFrame();
    expect(within(mixer()).getByText("+1.0 dBFS")).toBeInTheDocument();
    expect(within(mixer()).getByText("Clipping")).toHaveAttribute("role", "status");
    // The peak holds a moment, so a short clip is still readable once the level drops.
    meters.reading = { tracks: new Map(), master: [-20, -20] };
    flushFrame();
    expect(within(mixer()).getByText("+1.0 dBFS")).toBeInTheDocument();
  });
});
