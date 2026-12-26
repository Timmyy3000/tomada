import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { setHoldTime, usePush } from "../speedEdits";
import { Timeline } from "../Timeline";

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  const clips = () => store.getState().project!.sequence.clips;
  const clip = (id: string) => clips().find((c) => c.id === id)!;
  const user = userEvent.setup({ delay: null });
  const open = async () => {
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await user.click(screen.getByRole("button", { name: /^Speed/ }));
  };
  const type = async (label: string, text: string) => {
    const field = screen.getByRole("textbox", { name: label });
    await user.clear(field);
    await user.type(field, `${text}{Enter}`);
  };
  return { store, user, clip, clips, open, type };
}
const box = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const tag = (id: string) => box(id).querySelector("[data-speed]")?.textContent;

afterEach(() => {
  usePush.setState({ push: true });
  setHoldTime(1);
});

describe("the speed of a clip, by hand", () => {
  it("is typed in percent or as a length, with its sound, and shows on both", async () => {
    const { store, clip, open, type } = await setup();
    const was = clip("c-interview").duration;
    await open();
    expect(tag("c-interview")).toBeUndefined();
    await type("Speed in percent", "200");
    await waitFor(() => expect(clip("c-interview").speed).toBeCloseTo(2, 1));
    expect([clip("c-interview").duration, clip("c-interview-a").duration]).toEqual([Math.round(was / 2), Math.round(was / 2)]);
    expect([tag("c-interview"), tag("c-interview-a")]).toEqual(["200%", "200%"]);
    expect(box("c-interview").getAttribute("aria-label")).toContain(", 200%");
    expect(screen.getByText(`was ${(was / 30).toFixed(2)} s`)).toBeInTheDocument();
    await type("New length", String(was / 30));
    await waitFor(() => expect(clip("c-interview").speed).toBeUndefined());
    expect(clip("c-interview").duration).toBe(was);
    await act(async () => void (await store.getState().undo()));
    expect(tag("c-interview")).toBe("200%");
  });

  it("plays backwards at a switch, and forwards again", async () => {
    const { user, clip, open } = await setup();
    await open();
    const was = clip("c-interview");
    await user.click(screen.getByRole("switch", { name: "Play backwards" }));
    await waitFor(() => expect(clip("c-interview").speed).toBe(-1));
    expect(tag("c-interview")).toBe("");
    expect(box("c-interview").getAttribute("aria-label")).toContain(", backwards");
    await user.click(screen.getByRole("switch", { name: "Play backwards" }));
    await waitFor(() => expect(clip("c-interview")).toEqual(was));
  });

  it("holds the frame at the playhead, which is selected then and can last longer", async () => {
    const { store, user, clip, clips, open, type } = await setup();
    const { start, duration } = clip("c-interview");
    await open();
    act(() => store.getState().seek(start));
    expect(screen.getByRole("button", { name: "Hold" })).toBeDisabled();
    act(() => store.getState().seek(start + 20));
    await type("Seconds to hold it", "2");
    await user.click(screen.getByRole("button", { name: "Hold" }));
    await waitFor(() => expect(clips().some((c) => c.speed === 0)).toBe(true));
    const held = clips().find((c) => c.speed === 0)!;
    expect([held.start, held.duration]).toEqual([start + 20, 60]);
    expect(store.getState().selectedClipIds).toEqual([held.id]);
    // Too short here for more than its sign; with room it says how long.
    expect(box(held.id).textContent).toBe("");
    expect(box(held.id).querySelector("[data-speed] svg")).not.toBeNull();
    act(() => store.getState().setZoom(store.getState().zoom * 8));
    expect(tag(held.id)).toBe("2.00 s");
    const rest = () => clips().find((c) => c.trackId === held.trackId && c.start > held.start)!;
    expect([rest().start, rest().duration]).toEqual([start + 80, duration - 20]);
    await type("Hold for", "3");
    await waitFor(() => expect(clips().find((c) => c.id === held.id)!.duration).toBe(90));
    expect(rest().start).toBe(start + 110);
  });

  it("leaves later clips where they are when asked, and says when there is no room", async () => {
    const { store, clip, open, type } = await setup();
    await open();
    const seq = store.getState().project!.sequence;
    const end = clip("c-interview").start + clip("c-interview").duration;
    const next = seq.clips.find((c) => c.trackId === clip("c-interview").trackId && c.start >= end);
    act(() => usePush.setState({ push: false }));
    await type("Speed in percent", "10");
    if (next) {
      expect(await screen.findByText(/longer than there is room for/)).toBeInTheDocument();
      expect(clip("c-interview").speed).toBeUndefined();
    } else await waitFor(() => expect(clip("c-interview").speed).toBeCloseTo(0.1, 1));
  });

  it("goes a percent at a time by key, and is saved when the key is let go", async () => {
    const { store, clip, open } = await setup();
    await open();
    const slider = screen.getByRole("slider", { name: "Speed" });
    const was = clip("c-interview").duration;
    fireEvent.keyDown(slider, { key: "ArrowRight" });
    fireEvent.keyDown(slider, { key: "ArrowRight" });
    expect(slider).toHaveAttribute("aria-valuetext", "102%");
    expect(clip("c-interview").duration).toBe(was);
    await act(async () => void fireEvent.keyUp(slider, { key: "ArrowRight" }));
    await waitFor(() => expect(clip("c-interview").duration).toBe(Math.round((was * 100) / 102)));
    expect(screen.getByRole("textbox", { name: "Speed in percent" })).toHaveValue("102");
    await act(async () => void (await store.getState().undo()));
    expect(clip("c-interview").duration).toBe(was);
  });

  it("takes as long the other way round, also at an odd speed", async () => {
    const { store, user, clip, open } = await setup();
    await act(async () => void (await store.getState().edit({ type: "speed", clipId: "c-interview", duration: 101, backwards: false, push: true }, "x", "x")));
    await open();
    await user.click(screen.getByRole("switch", { name: "Play backwards" }));
    await waitFor(() => expect(clip("c-interview").speed).toBeLessThan(0));
    expect(clip("c-interview").duration).toBe(101);
  });

  it("deletes what isn't locked from the menu, as the key does, and opens no speeds of a locked clip", async () => {
    const { store, user, clips } = await setup();
    const track = store.getState().project!.sequence.clips.find((c) => c.id === "c-interview-a")!.trackId;
    await act(async () => void (await store.getState().edit({ type: "track", trackId: track, patch: { locked: true } }, "x", "x")));
    fireEvent.contextMenu(box("c-interview"), { button: 2 });
    const speed = screen.getByRole("menuitem", { name: /^Speed/ });
    act(() => speed.focus());
    fireEvent.keyDown(speed, { key: "ArrowRight" });
    expect(screen.queryByRole("menu", { name: "Speed" })).toBeNull();
    await user.click(screen.getByRole("menuitem", { name: /^Delete(?!,)/ }));
    await waitFor(() => expect(clips().some((c) => c.id === "c-interview")).toBe(false));
    expect(clips().some((c) => c.id === "c-interview-a")).toBe(true);
  });

  it("is in the clip's menu too", async () => {
    const { store, user, clip } = await setup();
    fireEvent.contextMenu(box("c-interview"), { button: 2, clientX: 40, clientY: 40 });
    const menu = screen.getByRole("menu", { name: "Clip" });
    expect(store.getState().selectedClipIds).toEqual(expect.arrayContaining(["c-interview", "c-interview-a"]));
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual([expect.stringContaining("Split"), expect.stringContaining("Trim start"), expect.stringContaining("Trim end"), "Speed100%", expect.stringContaining("close the gap"), expect.stringContaining("Delete")]);
    await user.click(within(menu).getByRole("menuitem", { name: /^Speed/ }));
    const speeds = screen.getByRole("menu", { name: "Speed" });
    expect(within(speeds).getByRole("menuitemradio", { name: "Normal speed" })).toHaveAttribute("aria-checked", "true");
    await user.click(within(speeds).getByRole("menuitemradio", { name: "Half speed" }));
    await waitFor(() => expect(clip("c-interview").speed).toBe(0.5));
    expect(screen.queryByRole("menu")).toBeNull();
    // Of several clips at once there is no one speed.
    act(() => store.getState().selectClips(["c-interview", "c-street"]));
    fireEvent.contextMenu(box("c-street"), { button: 2 });
    expect(within(screen.getByRole("menu", { name: "Clip" })).queryByRole("menuitem", { name: /^Speed/ })).toBeNull();
  });

  it("tells of a speed that changes on the way, and doesn't take that away", async () => {
    const { store, user, clip, open } = await setup();
    // From 3 s on it goes over to a quarter, from 6 s on back.
    const ramps = [{ at: 90, duration: 30, to: 0.25, from: 390 }, { at: 180, duration: 30, to: 1, from: 423.75 }];
    act(() => store.setState(({ project }) => ({ project: { ...project!, sequence: { ...project!.sequence, clips: project!.sequence.clips.map((c) => (c.id.startsWith("c-interview") ? { ...c, ramps } : c)) } } })));
    const was = clip("c-interview");
    await open();
    expect(screen.getByRole("button", { name: /^Speed/ })).toHaveTextContent("25% to 100%");
    expect(screen.getByText("Changes, 25% to 100%")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Speed in percent" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "New length" })).toBeNull();
    expect(screen.queryByRole("switch", { name: "Play backwards" })).toBeNull();
    // A frame of it can be held: that is a cut, and its ramps stay.
    expect(screen.getByRole("button", { name: "Hold" })).toBeInTheDocument();
    expect(box("c-interview").getAttribute("aria-label")).toContain(", speed changes, 25% to 100%");
    expect(box("c-interview").querySelector("[data-speed] svg")).not.toBeNull();
    fireEvent.contextMenu(box("c-interview"), { button: 2 });
    await user.click(screen.getByRole("menuitem", { name: /^Speed/ }));
    const speeds = screen.getByRole("menu", { name: "Speed" });
    for (const item of within(speeds).getAllByRole("menuitemradio")) {
      expect(item).toHaveAttribute("aria-disabled", "true");
      expect(item).toHaveAttribute("aria-checked", "false");
    }
    expect(clip("c-interview")).toEqual(was);
  });

  it("isn't offered by an engine that can't", async () => {
    const client = new FixtureClient();
    client.unsupported = (cap) => (cap === "speed" || cap === "hold" ? "too old" : null);
    const { store } = await setup(client);
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    expect(screen.queryByRole("button", { name: /^Speed/ })).toBeNull();
    fireEvent.contextMenu(box("c-interview"), { button: 2 });
    expect(within(screen.getByRole("menu", { name: "Clip" })).queryByRole("menuitem", { name: /^Speed/ })).toBeNull();
  });
});
