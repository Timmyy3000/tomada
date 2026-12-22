import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createLayoutStore, LAYOUT_STORAGE_KEY, SAVE_DEBOUNCE_MS } from "../store";
import { defaultLayout, LIMITS } from "../types";
import { isVisible } from "../model";
import { createEditorStore } from "../../../state/store";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { useLayout } from "../store";

class MemoryStorage {
  data = new Map<string, string>();
  writes = 0;
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.writes++;
    this.data.set(k, v);
  }
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("layout persistence", () => {
  it("first-run widths follow the window until the user sets one, and Reset layout lets them follow again ", () => {
    const storage = new MemoryStorage();
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
    const s = createLayoutStore(storage);
    expect([s.getState().layout.left.width, s.getState().layout.right.width]).toEqual([264, 428]);
    s.getState().followWindow(2048); // maximised
    expect([s.getState().layout.left.width, s.getState().layout.right.width]).toEqual([384, 460]);
    s.getState().resize("left", 400); // a drag
    s.getState().followWindow(1440);
    expect([s.getState().layout.left.width, s.getState().layout.right.width]).toEqual([400, 460]);
    s.flush();
    // Restarted: still the user's.
    const again = createLayoutStore(storage);
    again.getState().followWindow(2048);
    expect(again.getState().layout.left.width).toBe(400);
    again.getState().reset();
    again.getState().followWindow(1440);
    expect([again.getState().layout.left.width, again.getState().layout.right.width]).toEqual([264, 428]);
  });

  it("launched at another size, saved first-run widths follow the new window at once ", () => {
    const storage = new MemoryStorage();
    const wide = defaultLayout(2048); // no userSized
    expect([wide.left.width, wide.right.width, wide.userSized]).toEqual([384, 460, undefined]);
    storage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(wide));
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1280);
    const s = createLayoutStore(storage);
    const d = defaultLayout(1280);
    expect([s.getState().layout.left.width, s.getState().layout.right.width]).toEqual([d.left.width, d.right.width]);
    expect(d.left.width).not.toBe(384);
  });

  it("a layout from 0.2.0: widths no one set become today's, those someone set stay", () => {
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
    const saved = (left: number, right: number, more = {}) => {
      const storage = new MemoryStorage();
      const d = defaultLayout(1440);
      storage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify({ ...d, left: { ...d.left, width: left }, right: { ...d.right, width: right }, ...more }));
      const l = createLayoutStore(storage).getState().layout;
      return [l.left.width, l.right.width];
    };
    expect(saved(351, 336)).toEqual([264, 428]); // its first-run widths at 1440
    // Narrower windows, where they were under what is the least now.
    for (const [vw, left, right] of [[1100, 300, 320], [1280, 312, 320], [1366, 333, 320]] as const) {
      vi.spyOn(window, "innerWidth", "get").mockReturnValue(vw);
      const d = defaultLayout(vw);
      expect([vw, ...saved(left, right)]).toEqual([vw, d.left.width, d.right.width]);
    }
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(1440);
    expect(saved(400, 336, { userSized: true })).toEqual([400, 336]);
    expect(saved(400, 300, { userSized: true })).toEqual([400, 328]); // the narrowest it can be now
  });

  it("a timeline height the user sets doesn't stop the widths following", () => {
    const s = createLayoutStore(new MemoryStorage());
    s.getState().resize("timeline", 300);
    s.getState().followWindow(2048);
    expect(s.getState().layout.left.width).toBe(384);
  });

  it("starts from the default with empty storage", () => {
    expect(createLayoutStore(new MemoryStorage()).getState().layout).toEqual(defaultLayout(window.innerWidth));
  });

  it("round-trips a moved and resized layout through storage", () => {
    const storage = new MemoryStorage();
    const a = createLayoutStore(storage);
    a.getState().movePanel("properties", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" });
    a.getState().resize("right", 400);
    a.getState().resize("timeline", 250);
    a.getState().setCollapsed("left", true);
    vi.advanceTimersByTime(SAVE_DEBOUNCE_MS);
    const b = createLayoutStore(storage);
    expect(b.getState().layout).toEqual(a.getState().layout);
    expect(isVisible(b.getState().layout, "agent")).toBe(true);
    expect(b.getState().layout.right.width).toBe(400);
  });

  it("debounces writes during continuous resizing", () => {
    const storage = new MemoryStorage();
    const s = createLayoutStore(storage);
    for (let px = 328; px < 500; px += 4) {
      s.getState().resize("right", px);
      vi.advanceTimersByTime(16);
    }
    expect(storage.writes).toBe(0);
    vi.advanceTimersByTime(SAVE_DEBOUNCE_MS);
    expect(storage.writes).toBe(1);
    expect(JSON.parse(storage.data.get(LAYOUT_STORAGE_KEY)!).right.width).toBe(496);
  });

  it("flush writes a pending change at once", () => {
    const storage = new MemoryStorage();
    const s = createLayoutStore(storage);
    s.getState().resize("left", 300);
    s.flush();
    expect(storage.writes).toBe(1);
  });

  it("does not write when nothing changed", () => {
    const storage = new MemoryStorage();
    const s = createLayoutStore(storage);
    s.getState().focusPanel("agent");
    s.getState().setCollapsed("right", false);
    s.getState().movePanel("agent", { kind: "tab", side: "right", stackIndex: 0 });
    vi.advanceTimersByTime(SAVE_DEBOUNCE_MS * 2);
    expect(storage.writes).toBe(0);
  });

  it.each(["{broken", "null", "[]", JSON.stringify({ version: 9 }), JSON.stringify({ version: 1, left: 1, right: { stacks: "x", width: NaN } })])(
    "recovers from corrupt storage: %s",
    (raw) => {
      vi.spyOn(window, "innerWidth", "get").mockReturnValue(2000);
      const storage = new MemoryStorage();
      storage.data.set(LAYOUT_STORAGE_KEY, raw);
      const l = createLayoutStore(storage).getState().layout;
      expect([...l.left.stacks, ...l.right.stacks].flatMap((s) => s.tabs).sort()).toEqual(["agent", "media", "properties"]);
      // The first-run widths for this window , not the static default.
      expect([l.left.width, l.right.width]).toEqual([384, 460]);
    },
  );

  it("keeps working when storage throws on read and write", () => {
    const storage = {
      getItem: () => {
        throw new Error("SecurityError");
      },
      setItem: () => {
        throw new Error("QuotaExceededError");
      },
    };
    const s = createLayoutStore(storage);
    expect(s.getState().layout).toEqual(defaultLayout(window.innerWidth));
    s.getState().focusPanel("properties");
    expect(() => vi.advanceTimersByTime(SAVE_DEBOUNCE_MS)).not.toThrow();
    expect(() => s.getState().reset()).not.toThrow();
    expect(isVisible(s.getState().layout, "properties")).toBe(false);
  });

  it("works with no storage at all", () => {
    const s = createLayoutStore(null);
    s.getState().focusPanel("properties");
    expect(isVisible(s.getState().layout, "properties")).toBe(true);
  });

  it("reset restores the default and saves it immediately", () => {
    const storage = new MemoryStorage();
    const s = createLayoutStore(storage);
    s.getState().movePanel("media", { kind: "column", side: "right" });
    s.getState().reset();
    expect(s.getState().layout).toEqual(defaultLayout(window.innerWidth));
    expect(JSON.parse(storage.data.get(LAYOUT_STORAGE_KEY)!)).toEqual(defaultLayout(window.innerWidth));
    // The pending pre-reset write must not land afterwards.
    vi.advanceTimersByTime(SAVE_DEBOUNCE_MS);
    expect(JSON.parse(storage.data.get(LAYOUT_STORAGE_KEY)!)).toEqual(defaultLayout(window.innerWidth));
  });

  it("keeps the contract: resize clamps, null timeline, setCollapsed", () => {
    const s = createLayoutStore(null);
    s.getState().resize("left", 10);
    s.getState().resize("right", 10_000);
    s.getState().resize("timeline", 200);
    expect(s.getState().layout.left.width).toBe(LIMITS.left.min);
    expect(s.getState().layout.right.width).toBe(LIMITS.right.max);
    expect(s.getState().layout.timelineHeight).toBe(200);
    s.getState().resize("timeline", null);
    expect(s.getState().layout.timelineHeight).toBeNull();
    s.getState().setCollapsed("right", true);
    expect(s.getState().layout.right.collapsed).toBe(true);
  });
});

describe("layout stays out of the project", () => {
  it("never touches undo, the project or save state", async () => {
    vi.useRealTimers();
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const before = store.getState();
    const l = useLayout.getState();
    l.movePanel("properties", { kind: "split", side: "left", stackIndex: 0, edge: "bottom" });
    l.resize("left", 300);
    l.setCollapsed("right", true);
    l.reset();
    const after = store.getState();
    expect(after.project).toBe(before.project);
    expect(after.canUndo).toBe(before.canUndo);
    expect(after.saveState).toBe(before.saveState);
  });

  it("setDockTab, newChat and startPick focus panels through the layout store", async () => {
    vi.useRealTimers();
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    useLayout.getState().setCollapsed("right", true);
    store.getState().setDockTab("properties");
    expect(isVisible(useLayout.getState().layout, "properties")).toBe(true);
    store.getState().newChat();
    expect(isVisible(useLayout.getState().layout, "agent")).toBe(true);
    useLayout.getState().setCollapsed("right", true);
    expect(useLayout.getState().layout.right.collapsed).toBe(true);
    store.getState().startPick();
    expect(isVisible(useLayout.getState().layout, "agent")).toBe(true);
  });

  it("a new agent message never switches panels", async () => {
    vi.useRealTimers();
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    store.getState().newChat();
    store.getState().setDockTab("properties");
    const layout = useLayout.getState().layout;
    store.getState().setDraft("trim the intro");
    await store.getState().send();
    expect(store.getState().chats[0]!.messages.length).toBeGreaterThan(0);
    expect(useLayout.getState().layout).toBe(layout);
  });
});
