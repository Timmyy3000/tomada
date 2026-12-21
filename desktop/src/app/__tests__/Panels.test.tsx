import { act, fireEvent, render, screen } from "@testing-library/react";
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
  // 21F's first-run sizes for this window: Media 351, Agent/Properties 336, timeline 361 (upper panes 51%).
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
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1024);
    vi.spyOn(window, "innerHeight", "get").mockReturnValue(640);
    useLayout.getState().reset();
    const { user } = await setup();
    sep("Resize Media panel").focus();
    await user.keyboard("{End}");
    // 1024 − 16 padding − 44 rail − 24 gutters − 320 viewer − 320 dock.
    expect(layout().left.width).toBe(300);
    expect(sep("Resize timeline")).toHaveAttribute("aria-valuemax", String(640 - 56 - 16 - 8 - 200));
  });

  it("drive the grid from the layout store", async () => {
    const { user } = await setup();
    expect(shellVar("--media-width")).toBe("351px");
    expect(shellVar("--dock-width")).toBe("336px");
    expect(shellVar("--timeline-height")).toBe("361px");

    sep("Resize Media panel").focus();
    await user.keyboard("{ArrowRight}");
    expect(layout().left.width).toBe(367);
    expect(shellVar("--media-width")).toBe("367px");

    // The dock sits right of its divider: ArrowLeft widens it.
    sep("Resize Agent panel").focus();
    await user.keyboard("{Shift>}{ArrowLeft}{/Shift}");
    expect(layout().right.width).toBe(400);
    expect(sep("Resize Agent panel")).toHaveAttribute("aria-valuenow", "400");
  });

  it("previews a drag without writing the store until release", async () => {
    await setup();
    const s = sep("Resize Agent panel");
    fireEvent.pointerDown(s, { pointerId: 1, button: 0, clientX: 1000 });
    fireEvent.pointerMove(s, { pointerId: 1, clientX: 960 });
    expect(shellVar("--dock-width")).toBe("376px");
    expect(layout().right.width).toBe(336);
    fireEvent.pointerUp(s, { pointerId: 1, clientX: 960 });
    expect(layout().right.width).toBe(376);
  });

  it("Escape cancels a drag and leaves the expanded-viewer Escape alone", async () => {
    const { store } = await setup();
    act(() => store.getState().setExpanded(true));
    const s = sep("Resize Media panel");
    fireEvent.pointerDown(s, { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(s, { pointerId: 1, clientX: 400 });
    expect(shellVar("--media-width")).toBe("451px");
    fireEvent.keyDown(s, { key: "Escape" });
    expect(shellVar("--media-width")).toBe("351px");
    expect(layout().left.width).toBe(351);
    expect(store.getState().expanded).toBe(true);
  });

  it("timeline starts at 21F's share, a resize sets its height, and double-click returns it to the share", async () => {
    const { user } = await setup();
    expect(layout().timelineHeight).toBeNull();
    const s = sep("Resize timeline");
    expect(s).toHaveAttribute("aria-orientation", "horizontal");
    // 900 − 56 toolbar − 16 gaps − 8 pad − 459 (51% upper panes).
    expect(s).toHaveAttribute("aria-valuenow", "361");
    s.focus();
    await user.keyboard("{ArrowUp}");
    expect(layout().timelineHeight).toBe(377);
    expect(shellVar("--timeline-height")).toBe("377px");
    await user.dblClick(s);
    expect(layout().timelineHeight).toBeNull();
    expect(shellVar("--timeline-height")).toBe("361px");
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
    expect(layout().right).toMatchObject({ collapsed: false, width: 400 });
    expect(shellVar("--dock-width")).toBe("400px");
  });

  it("collapses Media from its header and the rail's Media button restores the last width", async () => {
    const { user } = await setup();
    sep("Resize Media panel").focus();
    await user.keyboard("{End}");
    const max = layout().left.width;
    await user.click(screen.getByRole("button", { name: "Collapse left panel" }));
    expect(layout().left.collapsed).toBe(true);
    expect(screen.queryByRole("region", { name: "Left panels" })).toBeNull();
    expect(screen.queryByRole("separator", { name: "Resize Media panel" })).toBeNull();
    const media = screen.getByRole("button", { name: "Media" });
    expect(media).toHaveFocus();
    expect(media).toHaveAttribute("aria-expanded", "false");
    await user.click(media);
    expect(layout().left).toMatchObject({ collapsed: false, width: max });
    expect(screen.getByRole("region", { name: "Left panels" })).toBeVisible();
    expect(shellVar("--media-width")).toBe(`${max}px`);
    expect(media).toHaveAttribute("aria-expanded", "true");
  });

  it("other rail tools still hide Media without collapsing it", async () => {
    const { user } = await setup();
    // Effects and Text take Media's place (17A, 18A); More still hides it.
    await user.click(screen.getByRole("button", { name: "More" }));
    expect(screen.queryByRole("region", { name: "Left panels" })).toBeNull();
    expect(screen.queryByRole("separator", { name: "Resize Media panel" })).toBeNull();
    expect(shellVar("--media-width")).toBe("0px");
    expect(shellVar("--media-gutter")).toBe("0px");
    expect(layout().left.collapsed).toBe(false);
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

    expect(layout().right).toMatchObject({ collapsed: false, width: 396 });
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
