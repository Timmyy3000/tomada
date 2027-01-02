import type { Shape } from "../../domain/review";

export const COLORS: Record<Shape["color"], string> = { red: "#ff5247", yellow: "#ffd54a" };
/** How thick a line is, of the picture's longer side. */
const THICK = 0.0085;
export const thick = (width: number, height: number) => Math.max(width, height) * THICK;

/** A shape as the path of an SVG or a canvas, in a picture of this size. */
export function pathOf({ kind, points }: Pick<Shape, "kind" | "points">, width: number, height: number): string {
  const at = points.map(([x, y]) => [x * width, y * height] as const);
  const p = ([x, y]: readonly [number, number]) => `${x.toFixed(1)} ${y.toFixed(1)}`;
  const [a, z] = [at[0]!, at.at(-1)!];
  if (kind === "box") return `M${p(a)}H${z[0].toFixed(1)}V${z[1].toFixed(1)}H${a[0].toFixed(1)}Z`;
  if (kind === "arrow") {
    const turn = Math.atan2(z[1] - a[1], z[0] - a[0]);
    const tip = Math.min(thick(width, height) * 5, Math.hypot(z[0] - a[0], z[1] - a[1]) * 0.6);
    const side = (by: number) => p([z[0] - tip * Math.cos(turn + by), z[1] - tip * Math.sin(turn + by)]);
    return `M${p(a)}L${p(z)}M${side(-0.5)}L${p(z)}L${side(0.5)}`;
  }
  // Through the middles between the points, so that a line drawn by hand is smooth.
  let d = `M${p(a)}`;
  for (let i = 1; i < at.length - 1; i++) d += `Q${p(at[i]!)} ${p([(at[i]![0] + at[i + 1]![0]) / 2, (at[i]![1] + at[i + 1]![1]) / 2])}`;
  return `${d}L${p(z)}`;
}

async function draw(picture: Blob, shapes: readonly Shape[]): Promise<Blob> {
  const image = await createImageBitmap(picture);
  try {
    const canvas = new OffscreenCanvas(image.width, image.height);
    const to = canvas.getContext("2d")!;
    to.drawImage(image, 0, 0);
    to.lineCap = to.lineJoin = "round";
    for (const s of shapes) {
      const path = new Path2D(pathOf(s, image.width, image.height));
      const w = thick(image.width, image.height);
      for (const [color, width] of [["rgb(0 0 0 / 0.35)", w * 1.7], [COLORS[s.color], w]] as const) {
        to.strokeStyle = color;
        to.lineWidth = width;
        to.stroke(path);
      }
    }
    return await canvas.convertToBlob({ type: "image/jpeg", quality: 0.88 });
  } finally {
    image.close();
  }
}
export const jpegOf = (picture: Blob) => draw(picture, []);
export const drawnPicture = draw;
