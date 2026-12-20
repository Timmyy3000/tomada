import { create } from "zustand";
import type { PanelId } from "./types";

/**
 * Where a docked panel can put its own header actions (Media's Import): an element in its tab
 * group's header, registered while the panel is the group's active tab. The panel portals its
 * controls into it, so their state stays inside the panel.
 */
export const useHeaderSlots = create<{ slots: Partial<Record<PanelId, HTMLElement>> }>()(() => ({ slots: {} }));

/** Ref callback for a header slot; clears only its own registration on unmount. */
export function headerSlotRef(panel: PanelId) {
  return (el: HTMLElement | null) => {
    if (!el) return;
    useHeaderSlots.setState(({ slots }) => ({ slots: { ...slots, [panel]: el } }));
    return () =>
      useHeaderSlots.setState(({ slots }) => {
        if (slots[panel] !== el) return {};
        const next = { ...slots };
        delete next[panel];
        return { slots: next };
      });
  };
}
