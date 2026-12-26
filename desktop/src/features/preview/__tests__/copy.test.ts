import { expect, it, vi } from "vitest";
import { copyCanvas, copyLayers } from "../copy";

it("draws a live picture from the corner, also right after the viewer's own layers", () => {
  let from = [1, 0, 0, 1, 0, 0];
  const drawn: number[][] = [];
  const g = { setTransform: (...m: number[]) => (from = m), transform: () => {}, fillRect: () => {}, drawImage: () => drawn.push(from) };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(g as unknown as null);
  const frame = document.createElement("div");
  const img = frame.appendChild(document.createElement("img"));
  for (const [el, w, h] of [[frame, 480, 270], [img, 480, 270]] as const) for (const k of ["client", "offset"]) Object.defineProperties(el, { [`${k}Width`]: { value: w }, [`${k}Height`]: { value: h } });
  Object.defineProperties(img, { complete: { value: true }, naturalWidth: { value: 480 }, naturalHeight: { value: 270 } });
  document.body.append(frame);
  const [to, live] = [document.createElement("canvas"), document.createElement("canvas")];
  [live.width, live.height] = [480, 270];
  expect(copyLayers(frame, to)).toBe(true);
  copyCanvas(live, to);
  expect(drawn).toEqual([
    [1, 0, 0, 1, 240, 135],
    [1, 0, 0, 1, 0, 0],
  ]);
  frame.remove();
  vi.restoreAllMocks();
});
