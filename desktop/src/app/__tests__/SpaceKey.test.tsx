import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EditorShell } from "../EditorShell";
import { useLayout } from "../layout/store";

vi.setConfig({ testTimeout: 30_000 });
const FPS = 30;

beforeEach(() => {
  // Playback is observed through the store; the clock itself must not run.
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  return () => vi.restoreAllMocks();
});

const rail = () => within(screen.getByRole("navigation", { name: "Tools" }));
async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  // 0:13: the playhead is over clips, so Trim end (W) is enabled.
  store.setState({ frame: 13 * FPS });
  render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  const user = userEvent.setup({ delay: null });
  /** Every playing change, to prove Space toggled exactly once. */
  const toggles: boolean[] = [];
  store.subscribe((s, prev) => s.playing !== prev.playing && toggles.push(s.playing));
  return { store, user, toggles };
}

const clipEl = () => document.querySelector<HTMLElement>('[data-clip-id="c-product"]')!;

describe("Space plays and pauses wherever focus is", () => {
  it("on the timeline Trim end button: toggles once and does not trim", async () => {
    const { store, user, toggles } = await setup();
    const split = rail().getByRole("button", { name: "Trim end to playhead" });
    expect(split).toBeEnabled();
    const clips = store.getState().project!.sequence.clips;
    split.focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
    expect(store.getState().project!.sequence.clips).toEqual(clips);
    await user.keyboard(" ");
    expect(toggles).toEqual([true, false]);
    expect(store.getState().project!.sequence.clips).toEqual(clips);
  });

  it("after clicking Mute A1: Space pauses and leaves A1 muted", async () => {
    const { store, user, toggles } = await setup();
    act(() => store.getState().setPlaying(true));
    toggles.length = 0;
    await user.click(screen.getByRole("button", { name: "Mute A1" }));
    const a1 = () => store.getState().project!.sequence.tracks.find((t) => t.id === "t-a1")!;
    expect(a1().muted).toBe(true);
    const unmute = screen.getByRole("button", { name: "Unmute A1" });
    expect(unmute).toHaveFocus();
    await user.keyboard(" ");
    expect(toggles).toEqual([false]);
    expect(a1().muted).toBe(true);
    expect(unmute).toHaveAttribute("aria-pressed", "true");
  });

  it("on the other track header buttons: no mute, hide or lock", async () => {
    const { store, user, toggles } = await setup();
    for (const name of ["Mute A1", "Hide V2", "Hide V1"]) {
      screen.getByRole("button", { name }).focus();
      await user.keyboard(" ");
    }
    expect(toggles).toEqual([true, false, true]);
    expect(store.getState().project!.sequence.tracks.some((t) => t.muted || t.hidden || t.locked)).toBe(false);
  });

  it("on the track role button: the menu stays closed", async () => {
    const { user, toggles } = await setup();
    const role = screen.getByRole("button", { name: "Track V1 role and colour" });
    role.focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
    expect(role).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("on a clip: toggles once and the selection is unchanged", async () => {
    const { store, user, toggles } = await setup();
    clipEl().focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("on the scrub and zoom sliders: toggles once and neither value moves", async () => {
    const { store, user, toggles } = await setup();
    const scrub = screen.getByRole("slider", { name: "Playhead" });
    const zoom = screen.getByRole("slider", { name: "Zoom" }) as HTMLInputElement;
    const zoomValue = zoom.value;
    scrub.focus();
    await user.keyboard(" ");
    expect(store.getState().frame).toBe(13 * FPS);
    zoom.focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true, false]);
    expect(zoom.value).toBe(zoomValue);
    expect(store.getState().zoom).toBe(1);
    expect(store.getState().frame).toBe(13 * FPS);
  });

  it("on the preview mute, rail and dock buttons: none of them activates", async () => {
    const { store, user, toggles } = await setup();
    const mute = screen.getByRole("button", { name: "Mute preview" });
    mute.focus();
    await user.keyboard(" ");
    expect(mute).toHaveAttribute("aria-pressed", "false");

    screen.getByRole("button", { name: "Effects" }).focus();
    await user.keyboard(" ");
    expect(store.getState().railTool).toBe("media");

    const activeTab = () => useLayout.getState().layout.right.stacks[0]!.active;
    const dockTab = activeTab();
    const other = screen.getByRole("tab", { name: dockTab === "agent" ? "Properties" : "Agent" });
    other.focus();
    await user.keyboard(" ");
    expect(activeTab()).toBe(dockTab);

    screen.getByRole("button", { name: "Collapse right panel" }).focus();
    await user.keyboard(" ");
    expect(useLayout.getState().layout.right.collapsed).toBe(false);

    expect(toggles).toEqual([true, false, true, false]);
  });

  it("on the Play button itself: toggles once, not twice", async () => {
    const { user, toggles } = await setup();
    screen.getByRole("button", { name: "Play" }).focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
    expect(screen.getByRole("button", { name: "Pause" })).toHaveFocus();
  });

  it("in the Media list: plays instead of previewing", async () => {
    const { store, user, toggles } = await setup();
    const row = within(screen.getByRole("listbox")).getAllByRole("option")[0]!;
    row.focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
    expect(store.getState().playTarget).toBe("timeline");
    // Enter adds the focused item at the playhead; it never plays.
    await user.keyboard("{Enter}");
    expect(toggles).toEqual([true]);
    expect(store.getState().toast?.text).toMatch(/^Added /);
  });

  it("with nothing focused, and on the page body", async () => {
    const { user, toggles } = await setup();
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard(" ");
    expect(toggles).toEqual([true]);
  });

  it("held down with key repeat: toggles once and the button still doesn't fire", async () => {
    const { store, user, toggles } = await setup();
    const clips = store.getState().project!.sequence.clips;
    const downs: boolean[] = [];
    const count = (e: KeyboardEvent) => downs.push(e.repeat);
    window.addEventListener("keydown", count, true);
    rail().getByRole("button", { name: "Trim end to playhead" }).focus();
    await user.keyboard("[Space>5/]");
    window.removeEventListener("keydown", count, true);
    expect(downs).toEqual([false, true, true, true, true]);
    expect(toggles).toEqual([true]);
    expect(store.getState().project!.sequence.clips).toEqual(clips);
  });

  it("stops the page from scrolling and the control from seeing the key", async () => {
    await setup();
    const split = rail().getByRole("button", { name: "Trim end to playhead" });
    const seen = vi.fn();
    split.addEventListener("keydown", seen);
    split.addEventListener("keyup", seen);
    const down = new KeyboardEvent("keydown", { key: " ", code: "Space", bubbles: true, cancelable: true });
    const up = new KeyboardEvent("keyup", { key: " ", code: "Space", bubbles: true, cancelable: true });
    split.dispatchEvent(down);
    split.dispatchEvent(up);
    expect(down.defaultPrevented).toBe(true);
    expect(up.defaultPrevented).toBe(true);
    expect(seen).not.toHaveBeenCalled();
  });
});

describe("Space keeps its meaning where it is typed or chosen", () => {
  it("Enter still activates a focused button", async () => {
    const { store, user, toggles } = await setup();
    const clips = store.getState().project!.sequence.clips;
    rail().getByRole("button", { name: "Trim end to playhead" }).focus();
    await user.keyboard("{Enter}");
    await act(async () => {});
    expect(store.getState().project!.sequence.clips).not.toEqual(clips);
    expect(toggles).toEqual([]);
  });

  it("typing in the Agent composer inserts a space and does not play", async () => {
    const { store, user, toggles } = await setup();
    act(() => store.getState().setDockTab("agent"));
    const draft = screen.getByRole("textbox", { name: "Request" });
    await user.click(draft);
    await user.keyboard("trim the intro");
    expect(draft).toHaveValue("trim the intro");
    expect(toggles).toEqual([]);
  });

  it("a press on the ruler, the playhead, a clip or the viewer leaves the composer, and Space plays; what was written stays", async () => {
    const { store, user, toggles } = await setup();
    act(() => store.getState().setDockTab("agent"));
    const draft = screen.getByRole("textbox", { name: "Request" });
    const places = ["[data-time-area]", "[data-playhead-head] > span", '[data-clip-id="c-product"]', '[aria-label="Timeline viewer"]', "[data-stage]"];
    for (const [i, place] of places.entries()) {
      act(() => draft.focus());
      // Only the press itself: these take it for a drag, so the browser moves no focus.
      fireEvent.pointerDown(document.querySelector(place)!, { button: 0 });
      fireEvent.pointerUp(window);
      expect(draft, place).not.toHaveFocus();
      await user.keyboard(" ");
      expect(toggles, place).toHaveLength(i + 1);
    }
    expect(draft).toHaveValue("");
    await user.type(draft, "trim the");
    fireEvent.pointerDown(document.querySelector("[data-time-area]")!, { button: 0 });
    fireEvent.pointerUp(window);
    await user.keyboard(" ");
    expect(draft).toHaveValue("trim the");
  });

  it("a press on the playhead saves a value typed in Properties, and puts a cleared one back, as leaving the field does", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    act(() => store.getState().setDockTab("properties"));
    const turned = () => store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!.transform?.rotation ?? 0;
    const field = () => screen.getByRole("textbox", { name: "Rotation in degrees" });
    const press = async () => {
      await act(async () => void fireEvent.pointerDown(document.querySelector("[data-playhead-head] > span")!, { button: 0 }));
      fireEvent.pointerUp(window);
    };
    await user.clear(field());
    await user.type(field(), "15");
    await press();
    expect(field()).not.toHaveFocus();
    await waitFor(() => expect(turned()).toBe(15));
    await user.clear(field());
    await press();
    await waitFor(() => expect(field()).toHaveValue("15"));
    expect(turned()).toBe(15);
  });

  it("a press while picking for the agent keeps the composer's place", async () => {
    const { store } = await setup();
    act(() => store.getState().setDockTab("agent"));
    const draft = screen.getByRole("textbox", { name: "Request" });
    act(() => draft.focus());
    act(() => store.getState().startPick());
    fireEvent.pointerDown(document.querySelector("[data-time-area]")!, { button: 0 });
    fireEvent.pointerUp(window);
    expect(draft).toHaveFocus();
  });

  it("typing in Media search inserts a space and does not play", async () => {
    const { user, toggles } = await setup();
    await user.click(screen.getByRole("button", { name: "Search media" }));
    const search = screen.getByRole("searchbox", { name: "Search media" });
    await user.click(search);
    await user.keyboard("a b");
    expect(search).toHaveValue("a b");
    expect(toggles).toEqual([]);
  });

  it("in a contenteditable element Space is left alone", async () => {
    const { toggles } = await setup();
    const box = document.createElement("div");
    box.setAttribute("contenteditable", "true");
    document.body.append(box);
    const e = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    box.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(false);
    expect(toggles).toEqual([]);
    box.remove();
  });

  it("IME composition is never taken", async () => {
    const { toggles } = await setup();
    const split = rail().getByRole("button", { name: "Trim end to playhead" });
    fireEvent.keyDown(split, { key: " ", isComposing: true });
    fireEvent.keyDown(split, { key: " ", keyCode: 229 });
    expect(toggles).toEqual([]);
  });

  it("modified Space is not play/pause", async () => {
    const { toggles } = await setup();
    const split = rail().getByRole("button", { name: "Trim end to playhead" });
    for (const mod of ["shiftKey", "ctrlKey", "altKey", "metaKey"]) fireEvent.keyDown(split, { key: " ", [mod]: true });
    expect(toggles).toEqual([]);
  });

  it("in an open menu Space chooses the item and does not play", async () => {
    const { store, user, toggles } = await setup();
    await user.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    const menu = screen.getByRole("menu", { name: "Track V1 role and colour" });
    await user.click(within(menu).getByRole("menuitem", { name: /^Role/ }));
    within(screen.getByRole("menu", { name: "Role" })).getByRole("menuitemradio", { name: "B-roll" }).focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([]);
    expect(store.getState().project!.sequence.tracks.find((t) => t.id === "t-v1")!.role).toBe("broll");
  });

  it("does not start playback while picking, and the focused button still doesn't fire", async () => {
    const { store, user, toggles } = await setup();
    act(() => store.getState().startPick());
    expect(store.getState().picking).not.toBeNull();
    const clips = store.getState().project!.sequence.clips;
    rail().getByRole("button", { name: "Trim end to playhead" }).focus();
    await user.keyboard(" ");
    expect(toggles).toEqual([]);
    expect(store.getState().playing).toBe(false);
    expect(store.getState().project!.sequence.clips).toEqual(clips);
  });
});
