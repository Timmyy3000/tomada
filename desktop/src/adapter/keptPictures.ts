import type { Frames } from "../domain/types";

/*
 * Home's picture of each project: a small JPEG in the webview's own storage, so in the app's data folder and never beside
 * the person's files. Where there is no such storage, or a picture can't be read, a project just has none.
 */

const STORE = "project-pictures";
const WIDTH = 960;
/** Darker than this everywhere (of 255) says nothing about a film: the next picture is tried. */
const BLACK = 20;
/** Seconds after the playhead where a picture is looked for when the one there is black. */
export const LOOK_ON_S = [1, 2, 4, 8, 16];

/** Whether pixels (RGBA) are black, or as good as. */
export function isBlack(rgba: ArrayLike<number>): boolean {
  for (let i = 0; i < rgba.length; i += 4) if (Math.max(rgba[i]!, rgba[i + 1]!, rgba[i + 2]!) >= BLACK) return false;
  return true;
}

/** The picture at `url`, small, or null when it is black. */
async function shrink(url: string, signal: AbortSignal): Promise<Blob | null> {
  const res = await fetch(url, { signal });
  if (!res.ok) throw new Error(`The picture can't be read (${res.status}).`);
  const image = await createImageBitmap(await res.blob());
  try {
    const by = Math.min(1, WIDTH / image.width);
    const canvas = new OffscreenCanvas(Math.max(1, Math.round(image.width * by)), Math.max(1, Math.round(image.height * by)));
    const at = canvas.getContext("2d", { willReadFrequently: true })!;
    at.drawImage(image, 0, 0, canvas.width, canvas.height);
    return isBlack(at.getImageData(0, 0, canvas.width, canvas.height).data) ? null : await canvas.convertToBlob({ type: "image/jpeg", quality: 0.82 });
  } finally {
    image.close();
  }
}

export class KeptPictures {
  /** Shown already in this run: one address for each picture, given back when it is replaced. */
  private readonly urls = new Map<string, string>();

  constructor(private readonly small: typeof shrink = shrink) {}

  private store(): Promise<Cache> | null {
    return typeof caches === "undefined" ? null : caches.open(STORE);
  }
  private at(key: string): string {
    return `${location.origin}/${STORE}/${encodeURIComponent(key)}`;
  }

  /** Keep the picture at `url`, the frame at the playhead, or the first after it (`later`) that isn't black. */
  async keep(key: string, url: string, later: (seconds: number) => Promise<string | null>, signal: AbortSignal): Promise<void> {
    const store = await this.store();
    let picture = store && (await this.small(url, signal));
    for (const s of picture || !store ? [] : LOOK_ON_S) {
      const next = await later(s);
      if (!next) break;
      if ((picture = await this.small(next, signal))) break;
    }
    if (!picture || signal.aborted) return;
    await this.put(key, picture);
  }

  private async put(key: string, picture: Blob): Promise<void> {
    await (await this.store())?.put(this.at(key), new Response(picture));
    this.letGo(key);
  }
  private letGo(key: string): void {
    const url = this.urls.get(key);
    if (url) URL.revokeObjectURL(url);
    this.urls.delete(key);
  }

  async url(key: string): Promise<string | undefined> {
    const known = this.urls.get(key);
    if (known) return known;
    const kept = await this.read(key);
    if (!kept) return undefined;
    const url = URL.createObjectURL(kept);
    this.letGo(key);
    this.urls.set(key, url);
    return url;
  }
  private async read(key: string): Promise<Blob | undefined> {
    const kept = await (await this.store())?.match(this.at(key));
    return kept?.blob();
  }

  /** Gone from the list, so its picture goes too. What puts it back, for Undo. */
  async remove(key: string): Promise<() => Promise<void>> {
    const picture = await this.read(key);
    await (await this.store())?.delete(this.at(key));
    this.letGo(key);
    return async () => void (picture && (await this.put(key, picture)));
  }
}

/** The frame to try `seconds` after `frame`; null past the film's end. */
export const laterFrame = (frame: Frames, seconds: number, fps: number, total: Frames): Frames | null => {
  const at = frame + Math.round(seconds * fps);
  return at < total ? at : null;
};
