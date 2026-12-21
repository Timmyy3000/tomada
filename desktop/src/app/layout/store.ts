import { create } from "zustand";
import { defaultLayout, LIMITS, type Layout, type PanelId, type ResizeTarget, type Side } from "./types";
import * as model from "./model";
import type { DockDest } from "./model";

/**
 * The editor layout store. Per user, kept in localStorage, never in the project store's undo
 * or the project file. The splitter work calls resize/setCollapsed/reset; docking calls the rest.
 */
export interface LayoutState {
  layout: Layout;
  /** Counts Reset layout calls, so views can react to a reset (panels scroll back to the top). */
  resets: number;
  /** Set a preferred size, clamped to LIMITS. `null` for the timeline returns it to track-count height. */
  resize(target: ResizeTarget, px: number | null): void;
  setCollapsed(side: Side, collapsed: boolean): void;
  /** The window is now `width` px wide: first-run widths follow it until the user sets one (21F). */
  followWindow(width: number): void;
  /** View → Reset layout. Restores the default layout for the window's width now, and saves it at once. */
  reset(): void;
  /** Dock a panel: join a tab group, split above or below a stack, or move into a column. */
  movePanel(panel: PanelId, dest: DockDest): void;
  /** Switch a stack to this tab. Leaves a collapsed column collapsed. */
  setActive(panel: PanelId): void;
  /** Make a panel visible: activate its tab and open its column. */
  focusPanel(panel: PanelId): void;
  /** Hide a panel without losing its place; see model.hidePanel. */
  hidePanel(panel: PanelId): void;
  /** Set one share per stack in a column (stack dividers); all `undefined` means even. */
  setShares(side: Side, shares: (number | undefined)[]): void;
}

export const LAYOUT_STORAGE_KEY = "tomada.layout.v1";
/** Resizing fires continuously; write once it settles. */
export const SAVE_DEBOUNCE_MS = 300;

type KeyValue = Pick<Storage, "getItem" | "setItem">;

/** localStorage, or null when the webview refuses access (private mode, blocked site data). */
function defaultStorage(): KeyValue | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

export function loadLayout(storage: KeyValue | null, viewportWidth = windowWidth()): Layout {
  const first = defaultLayout(viewportWidth);
  if (!storage) return first;
  try {
    const raw = storage.getItem(LAYOUT_STORAGE_KEY);
    return raw === null ? first : model.validateLayout(raw, first);
  } catch {
    return first;
  }
}

/** The window's width for first-run sizes (21F); 1440 where there is no window. */
const windowWidth = () => (typeof window === "undefined" ? 1440 : window.innerWidth);

const clamp = (target: ResizeTarget, px: number) => Math.round(Math.min(LIMITS[target].max, Math.max(LIMITS[target].min, px)));

export function createLayoutStore(storage: KeyValue | null = defaultStorage()) {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: Layout | null = null;

  const write = (layout: Layout) => {
    if (!storage) return;
    try {
      storage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(layout));
    } catch {
      // Quota or access errors: the layout still works for this session.
    }
  };
  const flush = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (pending) write(pending);
    pending = null;
  };
  const schedule = (layout: Layout) => {
    pending = layout;
    if (timer) clearTimeout(timer);
    timer = setTimeout(flush, SAVE_DEBOUNCE_MS);
  };

  const store = create<LayoutState>()((set, get) => {
    const apply = (proposed: Layout) => {
      if (proposed === get().layout) return;
      const next = model.unhideShown(proposed);
      set({ layout: next });
      schedule(next);
    };
    return {
      layout: loadLayout(storage),
      resets: 0,
      resize: (target, px) => {
        const { layout } = get();
        if (target === "timeline") apply({ ...layout, timelineHeight: px === null ? null : clamp("timeline", px) });
        else if (px !== null) apply({ ...layout, [target]: { ...layout[target], width: clamp(target, px) }, userSized: true });
      },
      followWindow: (width) => {
        const { layout } = get();
        if (layout.userSized) return;
        const d = defaultLayout(width);
        if (d.left.width !== layout.left.width || d.right.width !== layout.right.width) {
          apply({ ...layout, left: { ...layout.left, width: d.left.width }, right: { ...layout.right, width: d.right.width } });
        }
      },
      setCollapsed: (side, collapsed) => {
        const { layout } = get();
        if (layout[side].collapsed !== collapsed) apply({ ...layout, [side]: { ...layout[side], collapsed } });
      },
      reset: () => {
        pending = null;
        if (timer) clearTimeout(timer);
        timer = null;
        const fresh = defaultLayout(windowWidth());
        set((s) => ({ layout: fresh, resets: s.resets + 1 }));
        write(fresh);
      },
      movePanel: (panel, dest) => apply(model.movePanel(get().layout, panel, dest)),
      setActive: (panel) => apply(model.setActive(get().layout, panel)),
      focusPanel: (panel) => apply(model.focusPanel(get().layout, panel)),
      hidePanel: (panel) => apply(model.hidePanel(get().layout, panel)),
      setShares: (side, shares) => apply(model.setShares(get().layout, side, shares)),
    };
  });
  // Launched at another size than last time, with widths no one has set: they follow this window (21F).
  if (typeof window !== "undefined") store.getState().followWindow(window.innerWidth);
  return Object.assign(store, { flush });
}

export const useLayout = createLayoutStore();

// Do not lose the last resize when the window closes before the debounce fires.
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => useLayout.flush());
  // Maximised or resized: untouched first-run widths follow (21F).
  window.addEventListener("resize", () => useLayout.getState().followWindow(window.innerWidth));
}
