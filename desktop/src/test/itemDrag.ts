import { act, fireEvent } from "@testing-library/react";
import { beginItemDrag, routeFileDrag, type DragItem } from "../app/dnd/itemDrag";

type Target = Element | null | (() => Element | null);

/** jsdom has no layout: say which element is under the pointer from now on. */
export function hoverOver(target: Target) {
  Object.defineProperty(document, "elementFromPoint", {
    configurable: true,
    value: () => (typeof target === "function" ? target() : target),
  });
}

export function clearHover() {
  delete (document as unknown as { elementFromPoint?: unknown }).elementFromPoint;
}

const POINTER = 7;

/** Press a drag source (an element with a pointer-drag handler) at a point. */
export function pressOn(source: Element, x = 5, y = 5, init: Record<string, unknown> = {}) {
  fireEvent.pointerDown(source, { button: 0, buttons: 1, clientX: x, clientY: y, pointerId: POINTER, ...init });
}

/** Start dragging an item as if pressed at (0, 0), without a source element. */
export function pressItem(item: DragItem) {
  beginItemDrag(item, { clientX: 0, clientY: 0, pointerId: POINTER });
}

export function moveTo(target: Target, x: number, y = 50) {
  hoverOver(target);
  act(() => {
    fireEvent.pointerMove(window, { clientX: x, clientY: y, buttons: 1, pointerId: POINTER });
  });
}

export async function releaseAt(target: Target, x: number, y = 50) {
  hoverOver(target);
  await act(async () => {
    fireEvent.pointerUp(window, { clientX: x, clientY: y, pointerId: POINTER });
  });
}

/** An OS file drag as the desktop host reports it (CSS px), over `target`. */
export async function fileDrag(e: Parameters<typeof routeFileDrag>[0], target?: Target): Promise<boolean> {
  if (target !== undefined) hoverOver(target);
  let taken = false;
  await act(async () => {
    taken = routeFileDrag(e);
  });
  return taken;
}

/** Cancel a pointer drag left in progress (as the browser does on pointercancel). */
export function cancelPointer() {
  act(() => {
    fireEvent.pointerCancel(window, { pointerId: POINTER });
  });
  clearHover();
}
