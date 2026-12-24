import { usePreview } from "../features/preview/store";

/*
 * Animation frames for what has to go on while the editor's window is closed and the floating preview shows the film:
 * a hidden page gets none. Asked for in both windows, whichever draws first calls.
 */

let last = 0;
const waiting = new Map<number, () => void>();

export function nextFrame(call: FrameRequestCallback): number {
  const id = ++last;
  const small = usePreview.getState().small?.window;
  const run = () => {
    cancelFrame(id);
    // The page's own time: each window counts from its own start.
    call(performance.now());
  };
  const [here, there] = [requestAnimationFrame(run), small?.requestAnimationFrame(run)];
  waiting.set(id, () => {
    cancelAnimationFrame(here);
    if (there !== undefined) small!.cancelAnimationFrame(there);
  });
  return id;
}

export function cancelFrame(id: number): void {
  waiting.get(id)?.();
  waiting.delete(id);
}

/** Whether someone can see the film: in the editor, or in the floating preview. */
export const filmSeen = (): boolean => document.visibilityState !== "hidden" || usePreview.getState().small !== null;
