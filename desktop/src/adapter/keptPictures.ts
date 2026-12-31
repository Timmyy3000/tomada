import type { Frames } from "../domain/types";

/*
 * Home's picture of each project: a small JPEG in the webview's own storage, so in the app's data folder and never beside
 * the person's files. Where there is no such storage they last until the app closes.
 */

const STORE = "project-pictures";
const WIDTH = 960;
/** Darker than this everywhere (of 255) says nothing about a film: the next picture is tried. */
const BLACK = 20;
/** Two values (of 255) no further apart than this are the same colour. */
const PLAIN = 6;
/** Seconds after the playhead where a picture is looked for when the one there is black. */
export const LOOK_ON_S = [1, 2, 4, 8, 16];

/** What is kept with a project's picture, so that its card needs no engine. */
export interface About {
  /** When it was looked at, in ms: a file changed later is another film. */
  at: number;
  /** The file's own time then, once that is known. */
  modified?: number;
  /** The frame of the picture. */
  frame: Frames;
  name?: string;
  duration: Frames;
  fps: number;
  /** Nothing is in it. */
  empty?: true;
}

/** Whether pixels (RGBA) are all of one colour, or as good as: a canvas with nothing on it. */
export function isPlain(rgba: ArrayLike<number>): boolean {
  for (let i = 0; i < rgba.length; i += 4) for (let c = 0; c < 3; c++) if (Math.abs(rgba[i + c]! - rgba[c]!) > PLAIN) return false;
  return true;
}

/** Whether pixels (RGBA) are black, or as good as. */
export function isBlack(rgba: ArrayLike<number>): boolean {
  for (let i = 0; i < rgba.length; i += 4) if (Math.max(rgba[i]!, rgba[i + 1]!, rgba[i + 2]!) >= BLACK) return false;
  return true;
}

/** The picture at `url`, small, or null when it says nothing. */
async function shrink(url: string, signal: AbortSignal): Promise<Blob | null> {
  const res = await fetch(url, { signal });
  if (!res.ok) throw new Error(`The picture can't be read (${res.status}).`);
  return smallPicture(await res.blob());
}

/** A picture made small for Home, or null when it is black or all one colour. */
export async function smallPicture(picture: Blob): Promise<Blob | null> {
  const image = await createImageBitmap(picture);
  try {
    const by = Math.min(1, WIDTH / image.width);
    const canvas = new OffscreenCanvas(Math.max(1, Math.round(image.width * by)), Math.max(1, Math.round(image.height * by)));
    const at = canvas.getContext("2d", { willReadFrequently: true })!;
    at.drawImage(image, 0, 0, canvas.width, canvas.height);
    const { data } = at.getImageData(0, 0, canvas.width, canvas.height);
    return isBlack(data) || isPlain(data) ? null : await canvas.convertToBlob({ type: "image/jpeg", quality: 0.82 });
  } finally {
    image.close();
  }
}

/** What is used of a Cache. */
type Store = { put(at: string, r: Response): Promise<unknown>; match(at: string): Promise<{ blob(): Promise<Blob> } | undefined>; delete(at: string): Promise<unknown> };

function inMemory(): Store {
  const kept = new Map<string, Blob>();
  return {
    put: async (at, r) => kept.set(at, await r.blob()),
    match: async (at) => {
      const found = kept.get(at);
      return found && { blob: async () => found };
    },
    delete: async (at) => kept.delete(at),
  };
}

export class KeptPictures {
  /** Shown already in this run: one address for each picture, given back when it is replaced. */
  private readonly urls = new Map<string, string>();

  constructor(private readonly small: typeof shrink = shrink) {}

  private readonly memory = inMemory();
  private store(): Promise<Store> {
    return typeof caches === "undefined" ? Promise.resolve(this.memory) : caches.open(STORE).catch(() => this.memory);
  }
  private at(key: string): string {
    return `${location.origin}/${STORE}/${encodeURIComponent(key)}`;
  }

  /** Keep the picture at `url`, the frame at the playhead, or the first after it (`later`) that says something. */
  async keep(key: string, url: string, later: (seconds: number) => Promise<string | null>, signal: AbortSignal, about?: Omit<About, "at">): Promise<void> {
    const at = Date.now();
    let picture = await this.small(url, signal);
    for (const s of picture ? [] : LOOK_ON_S) {
      const next = await later(s);
      if (!next) break;
      if ((picture = await this.small(next, signal))) break;
    }
    if (!picture || signal.aborted) return;
    await this.put(key, picture, about && { ...about, at });
  }

  /** Keep `picture`, or none, and what there is to say about the film. */
  async put(key: string, picture: Blob | null, about?: About): Promise<void> {
    const store = await this.store();
    if (picture) await store.put(this.at(key), new Response(picture));
    else await store.delete(this.at(key));
    if (about) await this.note(key, about);
    this.letGo(key);
  }
  async note(key: string, about: About): Promise<void> {
    await (await this.store()).put(this.aboutAt(key), new Response(new Blob([JSON.stringify(about)])));
  }
  /** What was kept about it; nothing for a picture from before 0.9.7. */
  async about(key: string): Promise<About | undefined> {
    const kept = await (await this.store()).match(this.aboutAt(key));
    return kept && (JSON.parse(await (await kept.blob()).text()) as About);
  }
  private aboutAt(key: string): string {
    return `${this.at(key)}/about`;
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
    const kept = await (await this.store()).match(this.at(key));
    return kept?.blob();
  }

  /** Gone from the list, so its picture goes too. What puts it back, for Undo. */
  async remove(key: string): Promise<() => Promise<void>> {
    const [picture, about, store] = await Promise.all([this.read(key), this.about(key), this.store()]);
    await Promise.all([store.delete(this.at(key)), store.delete(this.aboutAt(key))]);
    this.letGo(key);
    return async () => void ((picture || about) && (await this.put(key, picture ?? null, about)));
  }
}

/** The frame to try `seconds` after `frame`; null past the film's end. */
export const laterFrame = (frame: Frames, seconds: number, fps: number, total: Frames): Frames | null => {
  const at = frame + Math.round(seconds * fps);
  return at < total ? at : null;
};
