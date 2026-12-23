import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { EditorShell } from "../EditorShell";
import { useLayout } from "../layout/store";

vi.setConfig({ testTimeout: 30_000 });

beforeEach(() => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  // The 11L window, so the preferred sizes fit without the small-window shrink (covered in fit.test.ts).
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(900);
  // First-run sizes for this window: Media 264, Agent/Properties 428, timeline 406.
  useLayout.getState().reset();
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
  const user = userEvent.setup({ delay: null });
  return { store, user };
}

const layout = () => useLayout.getState().layout;
const sep = (name: string) => screen.getByRole("separator", { name });
const shellVar = (name: string) => document.getElementById("left-panels")!.parentElement!.style.getPropertyValue(name);

describe("Panel dividers", () => {
  it("clamp to the room a small window leaves the viewer", async () => {
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1200);
    vi.spyOn(window, "innerHeight", "get").mockReturnValue(640);
    useLayout.getState().reset();
    const { user } = await setup();
    sep("Resize Media panel").focus();
    await user.keyboard("{End}");
    // 1200 − 56 rail − 8 padding − 24 gutters − 320 viewer − 328 dock.
    expect(layout().left.width).toBe(464);
    expect(sep("Resize timeline")).toHaveAttribute("aria-valuemax", String(640 - 48 - 8 - 8 - 200));
  });

  it("drive the grid from the layout store", async () => {
    const { user } = await setup();
    expect(shellVar("--media-width")).toBe("264px");
    expect(shellVar("--dock-width")).toBe("428px");
    expect(shellVar("--timeline-height")).toBe("406px");

    sep("Resize Media panel").focus();
    await user.keyboard("{ArrowRight}");
    expect(layout().left.width).toBe(280);
    expect(shellVar("--media-width")).toBe("280px");

    // The dock sits right of its divider: ArrowLeft widens it.
    sep("Resize Agent panel").focus();
    await user.keyboard("{Shift>}{ArrowLeft}{/Shift}");
    expect(layout().right.width).toBe(492);
    expect(sep("Resize Agent panel")).toHaveAttribute("aria-valuenow", "492");
  });

  it("previews a drag without writing the store until release", async () => {
    await setup();
    const s = sep("Resize Agent panel");
    fireEvent.pointerDown(s, { pointerId: 1, button: 0, clientX: 1000 });
    fireEvent.pointerMove(s, { pointerId: 1, clientX: 960 });
    expect(shellVar("--dock-width")).toBe("468px");
    expect(layout().right.width).toBe(428);
    fireEvent.pointerUp(s, { pointerId: 1, clientX: 960 });
    expect(layout().right.width).toBe(468);
  });

  it("Escape cancels a drag and leaves the expanded-viewer Escape alone", async () => {
    const { store } = await setup();
    act(() => store.getState().setExpanded(true));
    const s = sep("Resize Media panel");
    fireEvent.pointerDown(s, { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(s, { pointerId: 1, clientX: 400 });
    expect(shellVar("--media-width")).toBe("364px");
    fireEvent.keyDown(s, { key: "Escape" });
    expect(shellVar("--media-width")).toBe("264px");
    expect(layout().left.width).toBe(264);
    expect(store.getState().expanded).toBe(true);
  });

  it("timeline starts at its share of the window, a resize sets its height, and double-click returns it to the share", async () => {
    const { user } = await setup();
    expect(layout().timelineHeight).toBeNull();
    const s = sep("Resize timeline");
    expect(s).toHaveAttribute("aria-orientation", "horizontal");
    // 900 − 48 toolbar − 8 gap − 8 pad − 430 for the picture.
    expect(s).toHaveAttribute("aria-valuenow", "406");
    s.focus();
    await user.keyboard("{ArrowUp}");
    expect(layout().timelineHeight).toBe(422);
    expect(shellVar("--timeline-height")).toBe("422px");
    await user.dblClick(s);
    expect(layout().timelineHeight).toBeNull();
    expect(shellVar("--timeline-height")).toBe("406px");
  });

  it("collapses the dock from its divider and restores the last width", async () => {
    const { user } = await setup();
    sep("Resize Agent panel").focus();
    await user.keyboard("{Shift>}{ArrowLeft}{/Shift}");
    await user.keyboard("{Enter}");
    expect(layout().right.collapsed).toBe(true);
    expect(screen.queryByRole("separator", { name: "Resize Agent panel" })).toBeNull();
    expect(shellVar("--dock-width")).toBe("0px");
    const open = screen.getByRole("button", { name: "Open right panel" });
    expect(open).toHaveFocus();
    await user.click(open);
    expect(layout().right).toMatchObject({ collapsed: false, width: 492 });
    expect(shellVar("--dock-width")).toBe("492px");
  });

  it("collapses Media from the top bar and the rail's Media button restores the last width", async () => {
    const { user } = await setup();
    sep("Resize Media panel").focus();
    await user.keyboard("{End}");
    const max = layout().left.width;
    await user.click(screen.getByRole("button", { name: "Hide left panel" }));
    expect(layout().left.collapsed).toBe(true);
    expect(screen.queryByRole("region", { name: "Left panels" })).toBeNull();
    expect(screen.queryByRole("separator", { name: "Resize Media panel" })).toBeNull();
    const media = screen.getByRole("button", { name: "Media" });
    expect(media).toHaveAttribute("aria-expanded", "false");
    await user.click(media);
    expect(layout().left).toMatchObject({ collapsed: false, width: max });
    expect(screen.getByRole("region", { name: "Left panels" })).toBeVisible();
    expect(shellVar("--media-width")).toBe(`${max}px`);
    expect(media).toHaveAttribute("aria-expanded", "true");
  });

  it("a rail tool shows its panel in Media's place, opens a closed column, and closes its own", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Hide left panel" }));
    expect(shellVar("--media-width")).toBe("0px");
    expect(shellVar("--media-gutter")).toBe("0px");
    const effects = screen.getByRole("button", { name: "Effects" });
    await user.click(effects);
    expect(screen.getByRole("tab", { name: "Effects" })).toBeVisible();
    expect(effects).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Media" })).toHaveAttribute("aria-expanded", "false");
    await user.click(effects);
    expect(layout().left.collapsed).toBe(true);
    expect(effects).toHaveAttribute("aria-expanded", "false");
  });

  it("one button shows Agent and Properties one above the other, and puts them back as tabs", async () => {
    const { user } = await setup();
    const shape = () => layout().right.stacks.map((s) => s.tabs.join("+"));
    await user.click(screen.getByRole("button", { name: "Show Agent and Properties" }));
    expect(shape()).toEqual(["agent", "properties"]);
    expect(screen.getByRole("tabpanel", { name: "Agent" })).toBeVisible();
    expect(screen.getByRole("tabpanel", { name: "Properties" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Put Properties back in a tab" }));
    expect(shape()).toEqual(["agent+properties"]);
    expect(layout().right.stacks[0]!.active).toBe("agent");
  });

  it("the rail runs the timeline's tools, the mixer and Settings", async () => {
    const { store, user } = await setup();
    const rail = within(screen.getByRole("navigation", { name: "Tools" }));
    await user.click(rail.getByRole("button", { name: "Razor tool" }));
    expect(store.getState().tool).toBe("razor");
    await user.click(rail.getByRole("button", { name: "Selection tool" }));
    expect(store.getState().tool).toBe("select");
    // After a click the timeline's keys go on working; reached by keyboard, the button keeps the focus.
    await user.keyboard("c");
    expect(store.getState().tool).toBe("razor");
    await user.keyboard("v");
    expect(store.getState().tool).toBe("select");
    rail.getByRole("button", { name: "Razor tool" }).focus();
    await user.keyboard("{Enter}");
    expect(rail.getByRole("button", { name: "Razor tool" })).toHaveFocus();
    const snapping = store.getState().snapping;
    await user.click(rail.getByRole("button", { name: "Snapping" }));
    expect(store.getState().snapping).toBe(!snapping);
    const start = () => store.getState().project!.sequence.clips.find((c) => c.id === "c-street")!.duration;
    const was = start();
    act(() => {
      store.getState().selectClips(["c-street"]);
      store.getState().seek(30);
    });
    await act(async () => void (await user.click(rail.getByRole("button", { name: "Trim start to playhead" }))));
    expect(start()).toBe(was - 30);
    await user.click(rail.getByRole("button", { name: "Audio mixer" }));
    expect(store.getState().mixerOpen).toBe(true);
    // It is in the timeline: the right panels stay, and closing them leaves it open.
    expect(screen.getByRole("slider", { name: "Master level" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Hide right panel" }));
    expect(store.getState().mixerOpen).toBe(true);
    expect(layout().right.collapsed).toBe(true);
    await user.click(rail.getByRole("button", { name: "Settings" }));
    expect(store.getState().settings).toBe("general");
  });

  it("opening Properties or picking reopens a collapsed dock", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Collapse right panel" }));
    expect(layout().right.collapsed).toBe(true);
    act(() => store.getState().setDockTab("properties"));
    expect(layout().right.collapsed).toBe(false);
  });

  it("keeps the draft, playback, selection and mounted panels through resize and collapse", async () => {
    const { store, user } = await setup();
    const request = screen.getByRole("textbox", { name: "Request" });
    await user.type(request, "Tighten the intro");
    const clipId = store.getState().project!.sequence.clips[0]!.id;
    act(() => {
      store.getState().selectClips([clipId]);
      store.getState().setPlaying(true);
    });
    const frame = store.getState().frame;
    const zoom = store.getState().zoom;
    const viewer = screen.getByRole("region", { name: "Viewer" }).firstElementChild;
    const timeline = screen.getByRole("region", { name: "Timeline" }).firstElementChild;

    const right = sep("Resize Agent panel");
    fireEvent.pointerDown(right, { pointerId: 1, button: 0, clientX: 1000 });
    fireEvent.pointerMove(right, { pointerId: 1, clientX: 940 });
    fireEvent.pointerUp(right, { pointerId: 1, clientX: 940 });
    sep("Resize timeline").focus();
    await user.keyboard("{ArrowUp}");
    // Keyboard-only collapse, so no click lands anywhere that could pause or reselect.
    sep("Resize Agent panel").focus();
    await user.keyboard("{Enter}");
    screen.getByRole("button", { name: "Open right panel" }).focus();
    await user.keyboard("{Enter}");
    sep("Resize Media panel").focus();
    await user.keyboard("{Enter}");
    expect(layout().left.collapsed).toBe(true);
    expect(screen.getByRole("button", { name: "Media" })).toHaveFocus();

    expect(layout().right).toMatchObject({ collapsed: false, width: 488 });
    expect(screen.getByRole("textbox", { name: "Request" })).toBe(request);
    expect(request).toHaveValue("Tighten the intro");
    expect(screen.getByRole("region", { name: "Viewer" }).firstElementChild).toBe(viewer);
    expect(screen.getByRole("region", { name: "Timeline" }).firstElementChild).toBe(timeline);
    const s = store.getState();
    expect(s.playing).toBe(true);
    expect(s.selectedClipIds).toEqual([clipId]);
    expect(s.frame).toBe(frame);
    expect(s.zoom).toBe(zoom);
  });
});
