import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Window } from "@tauri-apps/api/window";
import type { Place } from "../../features/preview/grab";
import { isTauri } from "./host";

/** The floating preview's window, which the editor's page draws in. In a browser it is a pop-up. */
export interface SmallWindow {
  window: globalThis.Window;
  /** Where it is on the screen, in the screen's pixels. */
  place(): Promise<Place>;
  setPlace(to: Place): Promise<void>;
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
  for (let i = 0; !(page.document?.documentElement?.hasAttribute("data-small-window") && page.document.readyState === "complete"); i++) {
    if (i === 100 || page.closed) return page.close(), null;
    await new Promise((r) => setTimeout(r, 50));
  }
  let over = false;
  let pointed = () => {};
  const gone = () => {
    if (over) return;
    over = true;
    pointed();
    closed();
  };
  if (!isTauri()) {
    page.addEventListener("pagehide", gone);
    return {
      window: page,
      place: async () => ({ x: page.screenX, y: page.screenY, width: page.innerWidth, height: page.innerHeight }),
      setPlace: async (to) => page.moveTo(to.x, to.y),
      fullScreen: (on) => void (on ? page.document.documentElement.requestFullscreen() : page.document.exitFullscreen()).catch(said("full screen")),
      close: () => page.close(),
    };
  }
  const native = await Window.getByLabel(LABEL);
  if (!native) return null;
  // On a Mac the page isn't told of a pointer over it while another program is in front (src-tauri/src/mac.rs).
  pointed = await listen<boolean>("tomada://preview-pointed", (e) => page.document.documentElement.toggleAttribute("data-pointed", e.payload));
  const stop = await native.once("tauri://destroyed", gone);
  return {
    window: page,
    place: async () => {
      const [x, y, width, height] = await invoke<[number, number, number, number]>("preview_place");
      return { x, y, width, height };
    },
    setPlace: (to) => invoke("place_preview", { ...to }),
    fullScreen: (on) => void invoke("preview_full", { on }).catch(said("full screen")),
    close: () => {
      stop();
      void native.close().catch(said("closing"));
      gone();
    },
  };
}

/** The editor's window in front, also when it was closed and only this one was left (src-tauri/src/preview.rs). */
export const showEditor = async (): Promise<void> => (isTauri() ? invoke("show_editor") : window.focus());
