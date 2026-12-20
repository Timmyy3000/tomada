import type { FileDragEvent } from "../../app/dnd/itemDrag";
import { toCssPixels } from "../../app/dnd/itemDrag";

/** The part of a Tauri drag-drop event we read (see @tauri-apps/api/webview `DragDropEvent`). */
export type HostDragDrop =
  | { type: "enter"; paths: string[]; position: { x: number; y: number } }
  | { type: "over"; position: { x: number; y: number } }
  | { type: "drop"; paths: string[]; position: { x: number; y: number } }
  | { type: "leave" };

/**
 * Convert a host drag-drop event to page coordinates. Tauri reports physical
 * pixels from the webview's top-left; the page lays out in CSS pixels, which
 * are physical / devicePixelRatio (display scaling and page zoom included).
 */
export function toFileDragEvent(e: HostDragDrop, dpr: number): FileDragEvent {
  if (e.type === "leave") return { type: "leave" };
  const x = toCssPixels(e.position.x, dpr);
  const y = toCssPixels(e.position.y, dpr);
  return e.type === "over" ? { type: "over", x, y } : { type: e.type, paths: e.paths, x, y };
}

/**
 * Listen to OS file drags on the app window (desktop app only). Tauri's
 * handler takes them before the page sees them, with real paths. Resolves to
 * an unlisten function.
 */
export async function listenFileDrops(handler: (e: FileDragEvent) => void): Promise<() => void> {
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
    handler(toFileDragEvent(event.payload as HostDragDrop, window.devicePixelRatio || 1));
  });
  return () => void unlisten();
}
