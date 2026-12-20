import { create } from "zustand";
import { DEFAULT_LAYOUT, LIMITS, type Layout, type ResizeTarget, type Side } from "./types";

/**
 * Minimal layout store: the contract both panel workstreams build on.
 * The docking/persistence owner extends it (move/dock/split, saved-layout validation, persistence);
 * the splitter owner only calls the methods below.
 */
export interface LayoutState {
  layout: Layout;
  /** Set a preferred size, clamped to LIMITS. `null` for the timeline returns it to track-count height. */
  resize(target: ResizeTarget, px: number | null): void;
  setCollapsed(side: Side, collapsed: boolean): void;
  /** View → Reset layout. */
  reset(): void;
}

const clamp = (target: ResizeTarget, px: number) => Math.round(Math.min(LIMITS[target].max, Math.max(LIMITS[target].min, px)));

export const useLayout = create<LayoutState>()((set) => ({
  layout: DEFAULT_LAYOUT,
  resize: (target, px) =>
    set(({ layout }) => {
      if (target === "timeline") return { layout: { ...layout, timelineHeight: px === null ? null : clamp("timeline", px) } };
      if (px === null) return {};
      return { layout: { ...layout, [target]: { ...layout[target], width: clamp(target, px) } } };
    }),
  setCollapsed: (side, collapsed) => set(({ layout }) => ({ layout: { ...layout, [side]: { ...layout[side], collapsed } } })),
  reset: () => set({ layout: DEFAULT_LAYOUT }),
}));
