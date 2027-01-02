import type { Id } from "../../domain/types";

/*
 * What isn't in the notes' file yet, kept beside the page. localStorage is there at once, but a browser writes it to the
 * disk some seconds later: ended with everything else, or with the computer, it has lost them. Its database writes with
 * each change. The newer of the two counts.
 */
const KEY = "tomada.review:";
/** A disk isn't asked with every letter (ms). */
const PAUSE_MS = 250;
interface Kept {
  at: number;
}

let opened: Promise<IDBDatabase> | null = null;
const open = () =>
  (opened ??= new Promise((done, no) => {
    const asked = indexedDB.open("tomada.review", 1);
    asked.onupgradeneeded = () => asked.result.createObjectStore("kept");
    asked.onsuccess = () => done(asked.result);
    asked.onerror = () => no(asked.error);
  }));

const waits = new Map<Id, string>();
let timer: ReturnType<typeof setTimeout> | undefined;
async function toDisk() {
  const all = [...waits];
  waits.clear();
  try {
    const store = (await open()).transaction("kept", "readwrite", { durability: "strict" }).objectStore("kept");
    for (const [film, text] of all) store.put(text, film);
  } catch {
    // Without a database localStorage is what there is.
  }
}

/** `what`: null once there is nothing left to keep. That is kept too, or an older one would come back. */
export function keepFor(film: Id, what: object | null): void {
  const text = JSON.stringify({ ...what, at: Date.now() });
  try {
    if (what) localStorage.setItem(KEY + film, text);
    else localStorage.removeItem(KEY + film);
  } catch {
    // No storage: then it lasts as long as the window.
  }
  if (typeof indexedDB === "undefined") return;
  waits.set(film, text);
  clearTimeout(timer);
  timer = setTimeout(toDisk, what ? PAUSE_MS : 0);
}

const parse = (text: unknown): (Kept & Record<string, unknown>) | null => {
  try {
    const v = JSON.parse(text as string) as Kept | null;
    return v && { ...v, at: v.at ?? 0 };
  } catch {
    return null;
  }
};
export async function keptOf(film: Id): Promise<Record<string, unknown> | null> {
  let near: string | null = null;
  try {
    near = localStorage.getItem(KEY + film);
  } catch {
    // As above.
  }
  const far = typeof indexedDB === "undefined" ? null : await Promise.race([
    open().then((db) => new Promise((done) => {
      const asked = db.transaction("kept").objectStore("kept").get(film);
      asked.onsuccess = () => done(asked.result);
      asked.onerror = () => done(null);
    })).catch(() => null),
    // The notes don't wait for a database that says nothing.
    new Promise((done) => setTimeout(done, 1000)),
  ]);
  const [a, b] = [near === null ? null : parse(near), typeof far === "string" ? parse(far) : null];
  return a && b ? (a.at >= b.at ? a : b) : (a ?? b);
}
