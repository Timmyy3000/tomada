import { invoke } from "@tauri-apps/api/core";
import { Window } from "@tauri-apps/api/window";
import { isTauri } from "./host";

/** The floating preview's window, which the editor's page draws in. In a browser it is a pop-up. */
export interface SmallWindow {
  window: globalThis.Window;
  /** Follows the pointer until its button is let go. */
  drag(): void;
  fullScreen(on: boolean): void;
  close(): void;
}

const LABEL = "preview";
const said = (what: string) => (e: unknown) => console.error(`Floating preview: ${what} failed`, e);

/** Opens it, `width` by `height`. Null when there can be none. `closed`: it is gone, whoever closed it. */
export async function openSmallWindow(width: number, height: number, closed: () => void): Promise<SmallWindow | null> {
  const page = window.open("/preview.html", LABEL, `width=${width},height=${height}`);
  if (!page) return null;
  // What it opens with is an empty page: its own comes in its place.
  for (let i = 0; !(page.document?.documentElement.hasAttribute("data-small-window") && page.document.readyState === "complete"); i++) {
    if (i === 100 || page.closed) return page.close(), null;
    await new Promise((r) => setTimeout(r, 50));
  }
  let over = false;
  const gone = () => {
    if (over) return;
    over = true;
    closed();
  };
  if (!isTauri()) {
    page.addEventListener("pagehide", gone);
    return {
      window: page,
      drag: () => {},
      fullScreen: (on) => void (on ? page.document.documentElement.requestFullscreen() : page.document.exitFullscreen()).catch(said("full screen")),
      close: () => page.close(),
    };
  }
  const native = await Window.getByLabel(LABEL);
  if (!native) return null;
  const stop = await native.once("tauri://destroyed", gone);
  return {
    window: page,
    drag: () => void native.startDragging().catch(said("moving")),
    fullScreen: (on) => void native.setFullscreen(on).catch(said("full screen")),
    close: () => {
      stop();
      void native.close().catch(said("closing"));
      gone();
    },
  };
}

/** The editor's window in front, also when it was closed and only this one was left (src-tauri/src/preview.rs). */
export const showEditor = async (): Promise<void> => (isTauri() ? invoke("show_editor") : window.focus());
