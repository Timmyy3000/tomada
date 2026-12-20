import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { EditorShell } from "../../EditorShell";
import { useLayout } from "../store";
import { useDockDrag } from "../drag";
import { isVisible } from "../model";
import { DEFAULT_LAYOUT, type Side } from "../types";

vi.setConfig({ testTimeout: 30_000 });

/** Fake geometry: left column x 60–300, right column x 1100–1420, y 60–860, stacks split evenly, 44px tab bars. */
const COLUMN_X: Record<Side, [number, number]> = { left: [60, 300], right: [1100, 1420] };
function stackRect(side: Side, index: number) {
  const n = useLayout.getState().layout[side].stacks.length;
  const h = 800 / n;
  return { left: COLUMN_X[side][0], top: 60 + index * h, width: COLUMN_X[side][1] - COLUMN_X[side][0], height: h };
}
const rect = (r: { left: number; top: number; width: number; height: number }) =>
  ({ ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height, toJSON: () => r }) as DOMRect;

let original: typeof Element.prototype.getBoundingClientRect;
/** Height of both columns; a test can lower it before setup() for a short window. */
let columnHeight = 808;
beforeEach(() => {
  columnHeight = 808;
  vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  original = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function (this: Element) {
    const el = this as HTMLElement;
    // Columns are 808 px by default: two stacks of 400 px and the 8 px divider between them.
    if (el.dataset?.dockColumn) {
      return rect({ left: COLUMN_X[el.dataset.dockColumn as Side][0], top: 60, width: 240, height: columnHeight });
    }
    if (el.dataset?.dockStrip) return rect({ left: el.dataset.dockStrip === "left" ? 60 : 1324, top: 60, width: 96, height: 800 });
    if (el.dataset?.dockStack) {
      const [side, i] = el.dataset.dockStack.split(":") as [Side, string];
      return rect(stackRect(side, Number(i)));
    }
    if (el.hasAttribute?.("data-dock-header")) {
      const [side, i] = (el.closest("[data-dock-stack]") as HTMLElement).dataset.dockStack!.split(":") as [Side, string];
      return rect({ ...stackRect(side, Number(i)), height: 44 });
    }
    return original.call(this);
  };
});
afterEach(() => {
  Element.prototype.getBoundingClientRect = original;
  vi.restoreAllMocks();
});

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}

const layout = () => useLayout.getState().layout;
const shape = () => ({
  left: layout().left.stacks.map((s) => s.tabs.join("+")),
  right: layout().right.stacks.map((s) => s.tabs.join("+")),
});

async function menuMove(user: ReturnType<typeof userEvent.setup>, panel: string, item: string) {
  await user.click(screen.getByRole("button", { name: `${panel} panel options` }));
  await user.click(screen.getByRole("menuitem", { name: item }));
}

/** Press on a tab, move through points, then release or not. */
function drag(tab: HTMLElement, points: [number, number][]) {
  const r = tab.getBoundingClientRect();
  fireEvent.pointerDown(tab, { pointerId: 1, button: 0, isPrimary: true, clientX: r.left + 5, clientY: r.top + 5 });
  for (const [x, y] of points) act(() => void fireEvent.pointerMove(window, { pointerId: 1, clientX: x, clientY: y }));
}
const release = (x: number, y: number) => act(() => void fireEvent.pointerUp(window, { pointerId: 1, clientX: x, clientY: y }));

describe("rendering the layout", () => {
  it("renders the default as tab groups with tab, tablist and tabpanel roles", async () => {
    await setup();
    const left = screen.getByRole("region", { name: "Left panels" });
    expect(within(left).getByRole("tab", { name: "Media" })).toHaveAttribute("aria-selected", "true");
    const right = screen.getByRole("complementary", { name: "Right panels" });
    const agent = within(right).getByRole("tab", { name: "Agent" });
    expect(agent).toHaveAttribute("aria-selected", "true");
    expect(agent).toHaveAttribute("tabindex", "0");
    expect(within(right).getByRole("tab", { name: "Properties" })).toHaveAttribute("tabindex", "-1");
    const panel = screen.getByRole("tabpanel", { name: "Agent" });
    expect(agent).toHaveAttribute("aria-controls", panel.id);
    expect(screen.queryByRole("tabpanel", { name: "Properties" })).not.toBeInTheDocument();
  });

  it("arrow keys switch tabs within a group", async () => {
    const { user } = await setup();
    screen.getByRole("tab", { name: "Agent" }).focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveFocus();
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{Home}");
    expect(screen.getByRole("tab", { name: "Agent" })).toHaveAttribute("aria-selected", "true");
  });
});

describe("panel menu", () => {
  it("moves Properties to the left while the conversation stays open on the right", async () => {
    const { user } = await setup();
    await menuMove(user, "Agent", "Split below Properties"); // sanity: offered from Agent's menu too
    act(() => useLayout.getState().reset());
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    await menuMove(user, "Properties", "Move to left");
    expect(shape()).toEqual({ left: ["media", "properties"], right: ["agent"] });
    expect(within(screen.getByRole("region", { name: "Left panels" })).getByRole("tabpanel", { name: "Properties" })).toBeInTheDocument();
    expect(screen.getByRole("tabpanel", { name: "Agent" })).toBeInTheDocument();
    await act(async () => void (await new Promise((r) => setTimeout(r, 0))));
    expect(screen.getByRole("tab", { name: "Properties" })).toHaveFocus();
  });

  it("splits Agent and Properties in the right column so both are visible", async () => {
    const { user } = await setup();
    await menuMove(user, "Agent", "Split below Properties");
    expect(shape().right).toEqual(["properties", "agent"]);
    expect(screen.getByRole("tabpanel", { name: "Agent" })).toBeInTheDocument();
    expect(screen.getByRole("tabpanel", { name: "Properties" })).toBeInTheDocument();
  });

  it("offers only destinations that change something, and Hide", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Media panel options" }));
    const items = screen.getAllByRole("menuitem").map((b) => b.textContent);
    expect(items).toEqual(["Move to right", "Group with Agent and Properties", "Split above Agent and Properties", "Split below Agent and Properties", "Hide Media"]);
  });

  it("does not offer a move to the column the panel is already in", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Agent panel options" }));
    const items = screen.getAllByRole("menuitem").map((b) => b.textContent);
    expect(items).toContain("Move to left");
    expect(items).not.toContain("Move to right");
    expect(items).toContain("Split below Properties");
  });
});

describe("keeping panels mounted", () => {
  it("keeps the composer draft, Properties and the playhead through moves and tab switches", async () => {
    const { store, user } = await setup();
    const draft = screen.getByRole("textbox", { name: "Request" });
    await user.click(draft);
    await user.keyboard("trim the intro");
    act(() => {
      store.getState().seek(90);
      store.getState().selectClips([store.getState().project!.sequence.clips[0]!.id]);
    });
    const before = { frame: store.getState().frame, sel: store.getState().selectedClipIds, project: store.getState().project, canUndo: store.getState().canUndo };
    const propsNode = document.querySelector('[data-panel-host="properties"]')!.firstElementChild;

    await menuMove(user, "Agent", "Move to left");
    expect(screen.getByRole("textbox", { name: "Request" })).toBe(draft);
    expect(draft).toHaveValue("trim the intro");
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    await menuMove(user, "Properties", "Group with Agent");
    await user.click(screen.getByRole("tab", { name: "Agent" }));
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    act(() => useLayout.getState().setCollapsed("left", true));
    act(() => useLayout.getState().reset());

    expect(screen.getByRole("textbox", { name: "Request" })).toBe(draft);
    expect(draft).toHaveValue("trim the intro");
    expect(document.querySelector('[data-panel-host="properties"]')!.firstElementChild).toBe(propsNode);
    const s = store.getState();
    expect({ frame: s.frame, sel: s.selectedClipIds, project: s.project, canUndo: s.canUndo }).toEqual(before);
    expect(s.project).toBe(before.project);
  });

  it("restores scroll positions inside a panel after it moves", async () => {
    const { user } = await setup();
    const el = screen.getByTestId("agent-thread");
    // jsdom keeps scrollTop across a reparent; browsers reset it. Mimic the browser: moving any
    // ancestor of the thread zeroes its offset, so only restoreScroll can bring 120 back.
    let top = 0;
    Object.defineProperty(el, "scrollTop", { configurable: true, get: () => top, set: (v: number) => void (top = v) });
    const append = Node.prototype.appendChild;
    vi.spyOn(Node.prototype, "appendChild").mockImplementation(function <T extends Node>(this: Node, node: T): T {
      const result = append.call(this, node) as T;
      if (node.contains(el)) top = 0;
      return result;
    });
    el.scrollTop = 120;
    fireEvent.scroll(el);
    await menuMove(user, "Agent", "Move to left");
    expect(within(screen.getByRole("region", { name: "Left panels" })).getByTestId("agent-thread")).toBe(el);
    expect(el.scrollTop).toBe(120);
  });

  it("Reset layout scrolls every panel back to the top, including ones it brings back", async () => {
    const { user } = await setup();
    const scrolled = (panel: string) => {
      const el = document.querySelector(`[data-panel-host="${panel}"]`)!.firstElementChild as HTMLElement;
      el.scrollTop = 80;
      fireEvent.scroll(el);
      return el;
    };
    const agent = scrolled("agent");
    const props = scrolled("properties");
    await menuMove(user, "Agent", "Move to left");
    expect(agent.scrollTop).toBe(80);
    await user.click(screen.getByRole("button", { name: "View" }));
    await user.click(screen.getByRole("menuitem", { name: "Reset layout" }));
    expect(agent.scrollTop).toBe(0);
    expect(props.scrollTop).toBe(0);
    // And it stays at the top when Properties is shown again.
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    expect(props.scrollTop).toBe(0);
  });

  it("Reset layout keeps the Agent thread at its newest message", async () => {
    const { store, user } = await setup();
    act(() => store.getState().setDraft("trim the intro"));
    await act(async () => void (await store.getState().send()));
    const thread = document.querySelector<HTMLElement>('[data-panel-host="agent"] [data-scroll-end]')!;
    Object.defineProperty(thread, "scrollHeight", { configurable: true, value: 900 });
    thread.scrollTop = 40;
    fireEvent.scroll(thread);
    await user.click(screen.getByRole("button", { name: "View" }));
    await user.click(screen.getByRole("menuitem", { name: "Reset layout" }));
    expect(thread.scrollTop).toBe(900);
  });
});

describe("drag to dock", () => {
  it("previews only the destination under the pointer and splits on drop", async () => {
    await setup();
    const tab = screen.getByRole("tab", { name: "Properties" });
    // Left stack spans y 60–860; its body starts at 104. Bottom quarter → split below Media.
    drag(tab, [
      [1200, 70],
      [150, 800],
    ]);
    expect(useDockDrag.getState().drag?.dest).toEqual({ kind: "split", side: "left", stackIndex: 0, edge: "bottom" });
    const previews = document.querySelectorAll("[data-dock-preview]");
    expect(previews).toHaveLength(1);
    // Properties gets 0.4 of the Media stack (Media keeps 0.6), so the preview covers the bottom 320 px.
    expect((previews[0] as HTMLElement).style.top).toBe("540px");
    expect(screen.getByText("Properties", { selector: "div" })).toBeInTheDocument(); // ghost
    release(150, 800);
    expect(useDockDrag.getState().drag).toBeNull();
    expect(shape()).toEqual({ left: ["media", "properties"], right: ["agent"] });
    expect(isVisible(layout(), "agent") && isVisible(layout(), "properties")).toBe(true);
  });

  it("joins a tab group when dropped in the middle or on the tab bar", async () => {
    await setup();
    drag(screen.getByRole("tab", { name: "Agent" }), [[150, 400]]);
    expect(useDockDrag.getState().drag?.dest).toEqual({ kind: "tab", side: "left", stackIndex: 0 });
    release(150, 400);
    expect(shape()).toEqual({ left: ["media+agent"], right: ["properties"] });
    drag(screen.getByRole("tab", { name: "Properties" }), [[100, 70]]);
    release(100, 70);
    expect(shape()).toEqual({ left: ["media+agent+properties"], right: [] });
  });

  it("Escape cancels a drag", async () => {
    const { user } = await setup();
    drag(screen.getByRole("tab", { name: "Properties" }), [[150, 800]]);
    expect(useDockDrag.getState().drag).not.toBeNull();
    await user.keyboard("{Escape}");
    expect(useDockDrag.getState().drag).toBeNull();
    release(150, 800);
    expect(layout()).toEqual(DEFAULT_LAYOUT);
  });

  it("dropping where the panel already is previews nothing and changes nothing", async () => {
    await setup();
    const before = layout();
    drag(screen.getByRole("tab", { name: "Agent" }), [[1200, 400]]);
    expect(useDockDrag.getState().drag?.dest).toBeNull();
    expect(document.querySelector("[data-dock-preview]")).toBeNull();
    release(1200, 400);
    expect(layout()).toBe(before);
  });

  it("a plain click does not start a drag", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    expect(useDockDrag.getState().drag).toBeNull();
    expect(isVisible(layout(), "properties")).toBe(true);
  });

  it("moves into an empty column through its drop strip", async () => {
    await setup();
    act(() => useLayout.getState().movePanel("media", { kind: "tab", side: "right", stackIndex: 0 }));
    expect(screen.queryByRole("region", { name: "Left panels" })).not.toBeInTheDocument();
    drag(screen.getByRole("tab", { name: "Properties" }), [
      [1200, 400],
      [100, 400],
    ]);
    expect(document.querySelector('[data-dock-strip="left"]')).toHaveAttribute("data-active");
    release(100, 400);
    expect(shape()).toEqual({ left: ["properties"], right: ["agent+media"] });
    expect(screen.getByRole("region", { name: "Left panels" })).toBeInTheDocument();
  });
});

describe("collapse controls follow the docked panels", () => {
  it("each column's top stack collapses its column, and the rail's Media button follows Media to the right", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Collapse left panel" }));
    expect(layout().left.collapsed).toBe(true);
    act(() => useLayout.getState().reset());

    await menuMove(user, "Media", "Group with Agent and Properties");
    expect(shape()).toEqual({ left: [], right: ["agent+properties+media"] });
    const rail = screen.getByRole("button", { name: "Media" });
    expect(rail).toHaveAttribute("aria-expanded", "true");
    await user.click(rail);
    expect(layout().right.collapsed).toBe(true);
    expect(rail).toHaveAttribute("aria-expanded", "false");
    await user.click(rail);
    expect(layout().right.collapsed).toBe(false);
    expect(isVisible(layout(), "media")).toBe(true);
    expect(screen.getByRole("button", { name: "Collapse right panel" })).toHaveFocus();
  });

  it("a collapsed left column without Media gets its own reopen control, and focus goes to it", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    await menuMove(user, "Properties", "Move to left");
    await menuMove(user, "Media", "Move to right");
    expect(shape()).toEqual({ left: ["properties"], right: ["agent", "media"] });
    await user.click(screen.getByRole("button", { name: "Collapse left panel" }));
    expect(layout().left.collapsed).toBe(true);
    const reopen = screen.getByRole("button", { name: "Open left panel" });
    expect(reopen).toHaveFocus();
    await user.click(reopen);
    expect(layout().left.collapsed).toBe(false);
    expect(layout().right.collapsed).toBe(false);
    expect(screen.queryByRole("button", { name: "Open left panel" })).not.toBeInTheDocument();
  });

  it("a collapsed left column holding Media reopens from the rail's Media button, which gets focus", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Collapse left panel" }));
    expect(screen.queryByRole("button", { name: "Open left panel" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Media" })).toHaveFocus();
  });
});

describe("Media visibility has one rule", () => {
  const viewMediaChecked = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(screen.getByRole("button", { name: "View" }));
    const checked = screen.getByRole("menuitemcheckbox", { name: "Media" }).getAttribute("aria-checked");
    await user.keyboard("{Escape}");
    return checked;
  };

  it("Media grouped with other panels stays shown, and says so, under another rail tool", async () => {
    const { user } = await setup();
    await menuMove(user, "Media", "Group with Agent and Properties");
    await user.click(screen.getByRole("tab", { name: "Media" }));
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(screen.getByRole("tabpanel", { name: "Media" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Media" })).toHaveAttribute("aria-expanded", "true");
    expect(await viewMediaChecked(user)).toBe("true");
  });

  it("Media alone in its stack hides under another rail tool, and says so", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(screen.getByRole("button", { name: "Media" })).toHaveAttribute("aria-expanded", "false");
    expect(await viewMediaChecked(user)).toBe("false");
  });

  it("the rail's Media button hides only Media when another stack shares its column", async () => {
    const { user } = await setup();
    await menuMove(user, "Media", "Split below Agent and Properties");
    expect(shape().right).toEqual(["agent+properties", "media"]);
    const rail = screen.getByRole("button", { name: "Media" });
    await user.click(rail);
    expect(layout().right.collapsed).toBe(false);
    expect(screen.getByRole("tabpanel", { name: "Agent" })).toBeVisible();
    expect(isVisible(layout(), "media")).toBe(false);
    expect(rail).toHaveAttribute("aria-expanded", "false");
    await user.click(rail);
    expect(isVisible(layout(), "media")).toBe(true);
    expect(rail).toHaveAttribute("aria-expanded", "true");
  });
});

describe("Media header actions", () => {
  it("puts Import in the Media tab group's header, left of the panel menu, with no row of its own", async () => {
    await setup();
    const header = screen.getByRole("tab", { name: "Media" }).closest("[data-dock-header]") as HTMLElement;
    const buttons = within(header).getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent);
    expect(buttons).toEqual(["Import", "Media panel options", "Collapse left panel"]);
    expect(screen.getAllByRole("button", { name: "Import" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "Collapse left panel" })).toHaveLength(1);
    expect(screen.queryByRole("heading", { name: "Media" })).not.toBeInTheDocument();
  });

  it("Import in the tab header uses the native dialog in the desktop app", async () => {
    const { store, user } = await setup();
    const pickAndImport = vi.fn(async () => null);
    act(() => store.setState({ nativeImport: () => true, pickAndImport }));
    const click = vi.spyOn(screen.getByTestId("media-import-input") as HTMLInputElement, "click");
    const header = screen.getByRole("tab", { name: "Media" }).closest("[data-dock-header]") as HTMLElement;
    await user.click(within(header).getByRole("button", { name: "Import" }));
    expect(pickAndImport).toHaveBeenCalledTimes(1);
    expect(click).not.toHaveBeenCalled();
  });

  it("Import opens the file picker and follows Media when it moves", async () => {
    const { user } = await setup();
    const input = screen.getByTestId("media-import-input") as HTMLInputElement;
    const click = vi.spyOn(input, "click");
    await user.click(screen.getByRole("button", { name: "Import" }));
    expect(click).toHaveBeenCalledTimes(1);
    await menuMove(user, "Media", "Split below Agent and Properties");
    const header = screen.getByRole("tab", { name: "Media" }).closest("[data-dock-header]") as HTMLElement;
    expect(within(header).getByRole("button", { name: "Import" })).toBeInTheDocument();
    // Behind another tab it is hidden along with Media.
    await menuMove(user, "Agent", "Group with Media");
    expect(screen.queryByRole("button", { name: "Import" })).not.toBeInTheDocument();
  });

  it("keeps a left collapse control for whatever stack is left after Media moves right", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    await menuMove(user, "Properties", "Move to left");
    await menuMove(user, "Media", "Move to right");
    expect(shape()).toEqual({ left: ["properties"], right: ["agent", "media"] });
    const header = screen.getByRole("tab", { name: "Properties" }).closest("[data-dock-header]") as HTMLElement;
    await user.click(within(header).getByRole("button", { name: "Collapse left panel" }));
    expect(layout().left.collapsed).toBe(true);
    expect(screen.getAllByRole("button", { name: "Collapse right panel" })).toHaveLength(1);
  });
});

describe("names and references that follow the layout", () => {
  it("names dividers by what their column holds", async () => {
    const { user } = await setup();
    expect(screen.getByRole("separator", { name: "Resize Media panel" })).toBeInTheDocument();
    expect(screen.getByRole("separator", { name: "Resize Agent panel" })).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    expect(screen.getByRole("separator", { name: "Resize Properties panel" })).toBeInTheDocument();
    await menuMove(user, "Properties", "Move to left");
    expect(screen.getByRole("separator", { name: "Resize left panels" })).toBeInTheDocument();
    expect(screen.getByRole("separator", { name: "Resize Agent panel" })).toBeInTheDocument();
    await menuMove(user, "Agent", "Move to left");
    await menuMove(user, "Media", "Move to right");
    expect(screen.getByRole("separator", { name: "Resize Media panel" })).toBeInTheDocument();
    expect(screen.getByRole("separator", { name: "Resize left panels" })).toBeInTheDocument();
    act(() => useLayout.getState().movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "top" }));
    expect(screen.getByRole("separator", { name: "Resize right panels" })).toBeInTheDocument();
  });

  it("points the rail's Media button at the stack holding Media", async () => {
    const { user, store } = await setup();
    const rail = screen.getByRole("button", { name: "Media" });
    const controlled = () => document.getElementById(rail.getAttribute("aria-controls")!);
    expect(controlled()).toContainElement(screen.getByRole("tab", { name: "Media" }));
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    await menuMove(user, "Properties", "Move to left");
    await menuMove(user, "Media", "Split below Agent");
    expect(rail).toHaveAttribute("aria-controls", "stack-right-1");
    expect(controlled()).toContainElement(screen.getByRole("tab", { name: "Media" }));
    // Not on screen: the column it is docked in.
    act(() => store.getState().setRailTool("effects"));
    expect(rail).toHaveAttribute("aria-controls", "right-panels");
    expect(controlled()).not.toBeNull();
  });
});

describe("stack dividers", () => {
  const split = () => act(() => useLayout.getState().movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" }));
  const shares = () => layout().right.stacks.map((s) => Number(s.share!.toFixed(3)));
  const height = (i: number) => document.getElementById(`stack-right-${i}`)!.style.height;

  it("resizes two stacks from the keyboard within their minimums, and double-click evens them", async () => {
    const { user } = await setup();
    split();
    // Agent keeps 240 px and Properties 160 px of the 800 px left after the divider.
    const divider = screen.getByRole("separator", { name: "Resize Agent and Properties" });
    expect(divider).toHaveAttribute("aria-valuenow", "400");
    expect(divider).toHaveAttribute("aria-valuemin", "240");
    expect(divider).toHaveAttribute("aria-valuemax", "640");
    divider.focus();
    await user.keyboard("{ArrowDown}");
    expect(shares()).toEqual([0.52, 0.48]);
    await user.keyboard("{End}");
    expect(shares()).toEqual([0.8, 0.2]);
    await user.keyboard("{Home}");
    expect(shares()).toEqual([0.3, 0.7]);
    await user.dblClick(divider);
    expect(shares()).toEqual([0.5, 0.5]);
  });

  it("previews a pointer drag, writes on release, and Escape cancels", async () => {
    const { user } = await setup();
    split();
    const divider = screen.getByRole("separator", { name: "Resize Agent and Properties" });
    fireEvent.pointerDown(divider, { pointerId: 1, button: 0, clientY: 464 });
    fireEvent.pointerMove(divider, { pointerId: 1, clientY: 564 });
    expect(height(0)).toBe("500px");
    expect(height(1)).toBe("300px");
    expect(shares()).toEqual([0.5, 0.5]);
    await user.keyboard("{Escape}");
    expect(height(0)).toBe("400px");
    fireEvent.pointerDown(divider, { pointerId: 1, button: 0, clientY: 464 });
    fireEvent.pointerMove(divider, { pointerId: 1, clientY: 1000 });
    fireEvent.pointerUp(divider, { pointerId: 1, clientY: 1000 });
    expect(shares()).toEqual([0.8, 0.2]);
  });

  it("clamps rendering to each stack's minimum and keeps the stored shares", async () => {
    await setup();
    split();
    act(() => useLayout.getState().setShares("right", [0.95, 0.05]));
    expect(height(0)).toBe("640px");
    expect(height(1)).toBe("160px");
    expect(shares()).toEqual([0.95, 0.05]);
  });

  it("pushes past a stack at its minimum to shrink the next one", async () => {
    const { user } = await setup();
    act(() => {
      const l = useLayout.getState();
      l.movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
      l.movePanel("media", { kind: "split", side: "right", stackIndex: 1, edge: "bottom" });
    });
    // Shares 0.5, 0.2, 0.3 of 792 px, clamped: Properties and Media are raised to 160 and 280,
    // which Agent pays for (352).
    expect([0, 1, 2].map(height)).toEqual(["352px", "160px", "280px"]);
    const first = screen.getByRole("separator", { name: "Resize Agent and Properties" });
    const second = screen.getByRole("separator", { name: "Resize Properties and Media" });
    expect(first).toHaveAttribute("aria-valuemax", String(808 - 160 - 8 - 280 - 8));
    first.focus();
    await user.keyboard("{Home}");
    expect([0, 1, 2].map(height)).toEqual(["240px", "272px", "280px"]);
    second.focus();
    await user.keyboard("{Home}");
    expect([0, 1, 2].map(height)).toEqual(["240px", "160px", "392px"]);
    // Properties is at its minimum, so growing Agent takes from Media beyond it.
    first.focus();
    await user.keyboard("{End}");
    expect([0, 1, 2].map(height)).toEqual(["352px", "160px", "280px"]);
  });
});

describe("a window too short for the minimums", () => {
  it("keeps every stack at its minimum and scrolls the column", async () => {
    columnHeight = 300;
    await setup();
    act(() => {
      const l = useLayout.getState();
      l.movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
      l.movePanel("media", { kind: "split", side: "right", stackIndex: 1, edge: "bottom" });
    });
    const before = layout().right.stacks.map((s) => s.share);
    expect([0, 1, 2].map((i) => document.getElementById(`stack-right-${i}`)!.style.height)).toEqual(["240px", "160px", "280px"]);
    expect(document.querySelector('[data-dock-column="right"]')).toHaveAttribute("data-overflow");
    expect(document.querySelector('[data-dock-column="left"]')).not.toHaveAttribute("data-overflow");
    expect(layout().right.stacks.map((s) => s.share)).toEqual(before);
  });

  it("opens a stack menu outside the scrolling column, and it still works", async () => {
    columnHeight = 300;
    const { user } = await setup();
    act(() => {
      const l = useLayout.getState();
      l.movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" });
      l.movePanel("media", { kind: "split", side: "right", stackIndex: 1, edge: "bottom" });
    });
    const column = document.querySelector('[data-dock-column="right"]')!;
    expect(column).toHaveAttribute("data-overflow");
    await user.click(screen.getByRole("button", { name: "Media panel options" }));
    const menu = screen.getByRole("dialog", { name: "Media panel options" });
    expect(column.contains(menu)).toBe(false);
    expect(menu.parentElement).toBe(document.body);
    await user.click(screen.getByRole("menuitem", { name: "Move to left" }));
    expect(shape()).toEqual({ left: ["media"], right: ["agent", "properties"] });
    expect(screen.queryByRole("dialog", { name: "Media panel options" })).not.toBeInTheDocument();
  });
});

describe("refusing splits without room", () => {
  // A 500 px column holds Agent (240) and Properties (160) with a divider, but not Media (280) too.
  const two = async (height = 500) => {
    columnHeight = height;
    const ctx = await setup();
    act(() => useLayout.getState().movePanel("properties", { kind: "split", side: "right", stackIndex: 0, edge: "bottom" }));
    return ctx;
  };

  it("disables menu splits with the reason, and keeps the rest", async () => {
    const { user } = await two();
    await user.click(screen.getByRole("button", { name: "Media panel options" }));
    const below = screen.getByRole("menuitem", { name: /Split below Properties/ });
    expect(below).toHaveAttribute("aria-disabled", "true");
    expect(below).toHaveAccessibleDescription("Not enough room to split here");
    const before = layout();
    await user.click(below);
    expect(layout()).toBe(before);
    expect(screen.getByRole("menuitem", { name: "Group with Properties" })).not.toHaveAttribute("aria-disabled");
  });

  it("allows a split while the minimums still fit", async () => {
    const { user } = await two(808);
    await user.click(screen.getByRole("button", { name: "Media panel options" }));
    expect(screen.getByRole("menuitem", { name: /Split below Properties/ })).not.toHaveAttribute("aria-disabled");
  });

  it("shows the reason in the drop preview and refuses the drop", async () => {
    await two();
    const before = layout();
    // Properties' stack spans y 460–860 (right:1); its bottom quarter splits.
    drag(screen.getByRole("tab", { name: "Media" }), [
      [1200, 120],
      [1200, 840],
    ]);
    expect(useDockDrag.getState().drag?.dest).toBeNull();
    const preview = document.querySelector("[data-dock-preview]")!;
    expect(preview).toHaveAttribute("data-refused");
    expect(preview).toHaveTextContent("Not enough room to split here");
    release(1200, 840);
    expect(layout()).toBe(before);
    // The middle of the same stack still joins it.
    drag(screen.getByRole("tab", { name: "Media" }), [[1200, 660]]);
    expect(useDockDrag.getState().drag?.dest).toEqual({ kind: "tab", side: "right", stackIndex: 1 });
    release(1200, 660);
  });
});
