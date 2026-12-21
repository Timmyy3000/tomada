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

  it("lists each sound track with mute (saved) and solo (listening only); levels wait for the engine", async () => {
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

    for (const name of ["Audio level", "Music level", "Master level"]) expect(screen.getByRole("slider", { name })).toBeDisabled();
    expect(within(mixer()).getByRole("button", { name: "Reset levels" })).toBeDisabled();
    expect(within(mixer()).getByText(/levels come with the next engine update/)).toBeInTheDocument();
  });

  it("meters each track and the mix, and says when the mix clips", async () => {
    const store = await setup();
    act(() => store.getState().setMixerOpen(true));
    expect(within(mixer()).getByText("–")).toBeInTheDocument(); // nothing read yet
    meters.reading = { tracks: new Map([["t-a1", -12]]), master: [-6, -4] };
    flushFrame();
    expect(within(track("t-a1")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-12");
    expect(within(track("t-a2")).getByRole("meter")).toHaveAttribute("aria-valuenow", "-48"); // nothing played there
    expect(within(mixer()).getByText("-4.0 dBFS")).toBeInTheDocument();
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
