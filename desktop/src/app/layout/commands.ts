import { useLayout } from "./store";
import type { PanelId } from "./types";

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
