import { useLayout } from "./store";
import { isVisible, locate } from "./model";
import type { PanelId } from "./types";

export const HISTORY_LIST_ID = "history-list";
export const HISTORY_BUTTON_ID = "history-button";

/** What was in front, and whether its column was closed, before History came. */
let before: { panel: PanelId; collapsed: boolean } | null = null;

/** Opens History as a tab beside Agent, with the keyboard in its list, or closes it and shows what was there. */
export function toggleHistory(): void {
  const l = useLayout.getState();
  const at = locate(l.layout, "history");
  if (at && isVisible(l.layout, "history")) {
    const inside = document.activeElement?.closest('[data-panel-host="history"], [data-dock-header]');
    const beside = l.layout[at.side].stacks[at.stackIndex]!.tabs;
    l.hidePanel("history");
    if (before && beside.includes(before.panel)) {
      l.setActive(before.panel);
      if (before.collapsed) l.setCollapsed(at.side, true);
    }
    before = null;
    if (inside) document.getElementById(HISTORY_BUTTON_ID)?.focus();
    return;
  }
  if (!at) {
    const agent = locate(l.layout, "agent")!;
    const column = l.layout[agent.side];
    before = { panel: column.stacks[agent.stackIndex]!.active, collapsed: column.collapsed };
  }
  l.focusPanel("history");
  setTimeout(() => document.getElementById(HISTORY_LIST_ID)?.focus(), 0);
}

/**
 * View commands for the native host menu. The Tauri side can call them with
 * `window.eval("window.__tomadaView.resetLayout()")` until the menu is wired to events.
 */
export const viewCommands = {
  resetLayout: () => useLayout.getState().reset(),
  showPanel: (panel: PanelId) => useLayout.getState().focusPanel(panel),
  hidePanel: (panel: PanelId) => useLayout.getState().hidePanel(panel),
};

declare global {
  interface Window {
    __tomadaView?: typeof viewCommands;
  }
}

export function installViewCommands(target: Window = window) {
  target.__tomadaView = viewCommands;
}
