import type { SmallWindow } from "../../adapter/host/smallWindow";

/*
 * Moving and sizing the floating preview. Its page follows the pointer and says where the window goes: the system's own
 * way, asked for from another window, stays stuck after a click that moves nothing (tao 0.38, `dragging`).
 */

/** A window on the screen, in its pixels. */
export interface Place {
  x: number;
  y: number;
  width: number;
  height: number;
}
const keyOf = (p: Place) => [p.x, p.y, p.width, p.height].join();
/** What is held: the picture, or an edge or corner by its compass points. */
export type Held = "move" | "n" | "e" | "s" | "w" | "ne" | "nw" | "se" | "sw";
export const EDGES: Exclude<Held, "move">[] = ["n", "e", "s", "w", "ne", "nw", "se", "sw"];

/** The narrowest, and the lowest, it gets (CSS px). */
const LEAST = { width: 240, height: 135 };

/** Where the window is once the pointer has gone `dx`, `dy` from where it was pressed. Sizing keeps its shape, and what is opposite stays. */
export function placed(from: Place, held: Held, dx: number, dy: number, scale = 1): Place {
  if (held === "move") return { ...from, x: Math.round(from.x + dx), y: Math.round(from.y + dy) };
  const shape = from.width / from.height;
  const wider = held.includes("e") ? dx : held.includes("w") ? -dx : null;
  const higher = held.includes("s") ? dy : held.includes("n") ? -dy : null;
  // A corner goes with the way the pointer went furthest.
  const grown = Math.max(wider ?? -Infinity, higher === null ? -Infinity : higher * shape);
  const width = Math.round(Math.max(from.width + grown, LEAST.width * scale, LEAST.height * scale * shape));
  const height = Math.round(width / shape);
  return { width, height, x: held.includes("w") ? from.x + from.width - width : from.x, y: held.includes("n") ? from.y + from.height - height : from.y };
}

/** From a press until it is let go. */
export async function grab(small: SmallWindow, held: Held, press: { pointerId: number; screenX: number; screenY: number; currentTarget: Element }): Promise<void> {
  const { pointerId, screenX, screenY, currentTarget: el } = press;
  const page = small.window;
  let to = { x: screenX, y: screenY };
  let over = false;
  let wake = () => {};
  const move = (e: PointerEvent) => {
    if (e.pointerId !== pointerId) return;
    to = { x: e.screenX, y: e.screenY };
    wake();
  };
  const end = (e: PointerEvent) => {
    if (e.pointerId !== pointerId) return;
    // Where it was let go counts; a grip the system took away has no place.
    if (e.type === "pointerup") to = { x: e.screenX, y: e.screenY };
    over = true;
    wake();
  };
  // Outside the window it still hears of the pointer.
  el.setPointerCapture?.(pointerId);
  page.addEventListener("pointermove", move);
  page.addEventListener("pointerup", end);
  page.addEventListener("pointercancel", end);
  try {
    const from = await small.place();
    let was = keyOf(from);
    for (;;) {
      const aim = to;
      const scale = page.devicePixelRatio;
      const next = placed(from, held, (aim.x - screenX) * scale, (aim.y - screenY) * scale, scale);
      const key = keyOf(next);
      // One at a time, and the newest place, not each in turn. A click goes nowhere.
      if (key !== was) await small.setPlace(next);
      was = key;
      if (to !== aim) continue;
      if (over) return;
      await new Promise<void>((r) => (wake = r));
    }
  } finally {
    page.removeEventListener("pointermove", move);
    page.removeEventListener("pointerup", end);
    page.removeEventListener("pointercancel", end);
  }
}
