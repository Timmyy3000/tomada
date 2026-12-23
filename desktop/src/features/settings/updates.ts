import { useEffect } from "react";
import { create } from "zustand";
import { version as own } from "../../../package.json";
import { devApp } from "../../devApp";
import { isTauri } from "../../adapter/host/host";

/*
 * Whether a newer Tomada is out, from the list of releases GitHub gives anyone. Only looked at: nothing is downloaded or
 * installed, and the request carries nothing of the person's. What it answers is someone else's text, shown as text.
 */

const RELEASES = "https://api.github.com/repos/Timmyy3000/tomada/releases?per_page=20";
/** The quiet look: this long after the last one, and this long after the start, which has better things to do (ms). */
const DAY = 24 * 60 * 60 * 1000;
const AFTER_START = 15_000;
/** A Tomada left open for days asks itself this often whether it is time. */
const HOUR = 60 * 60 * 1000;
const PATIENCE = 10_000;
const KEYS = { auto: "tomada.updates.auto", last: "tomada.updates.last" };

export interface Release {
  version: string;
  /** What is new, in a line or two. */
  says: string;
}
interface Updates {
  /** Looks by itself once a day. */
  auto: boolean;
  /** When GitHub last answered, in ms, and the newest there was then. */
  checked: number | null;
  newest: Release | null;
  looking: boolean;
  /** The person asked, and there was no answer. */
  failed: boolean;
}

const read = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const keep = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // No storage: for this run only.
  }
};

const parts = (version: string) => /^(\d{1,5})\.(\d{1,5})\.(\d{1,5})$/.exec(version)?.slice(1).map(Number);
/** Whether `a` comes after `b`. */
export function isNewer(a: string, b: string): boolean {
  const [x, y] = [parts(a), parts(b)];
  if (!x || !y) return false;
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i]! > y[i]!;
}

const LONGEST = 220;
/** The first paragraph of a release's notes without its marks, as far as whole sentences go in a line or two. */
export function inBrief(notes: string): string {
  const first = notes.split(/\r?\n\s*\r?\n/).map((p) => p.trim()).find((p) => p && !p.startsWith("#") && !p.startsWith("<")) ?? "";
  const plain = first.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/[*`]/g, "").replace(/\s+/g, " ").trim();
  if (plain.length <= LONGEST) return plain;
  const cut = plain.slice(0, LONGEST);
  const end = cut.search(/[.!?] [^.!?]*$/);
  return end > 40 ? cut.slice(0, end + 1) : `${cut.slice(0, cut.lastIndexOf(" ")).trimEnd()}…`;
}

/** The newest version in GitHub's answer, by its number. Every release is a pre-release there while Tomada is in alpha. */
export function newestOf(answer: unknown): Release | null {
  if (!Array.isArray(answer)) throw new Error("not a list of releases");
  let newest: Release | null = null;
  for (const r of answer as { tag_name?: unknown; draft?: unknown; body?: unknown }[]) {
    const version = typeof r?.tag_name === "string" && r.tag_name.startsWith("v") ? r.tag_name.slice(1) : "";
    if (r?.draft || !parts(version) || (newest && !isNewer(version, newest.version))) continue;
    newest = { version, says: inBrief(typeof r.body === "string" ? r.body : "") };
  }
  return newest;
}

function remembered(): Pick<Updates, "auto" | "checked" | "newest"> {
  const auto = read(KEYS.auto) !== "off";
  try {
    const { at, version, says } = JSON.parse(read(KEYS.last) ?? "") as { at: unknown; version: unknown; says: unknown };
    if (typeof at !== "number") throw new Error();
    return { auto, checked: at, newest: typeof version === "string" && parts(version) && typeof says === "string" ? { version, says } : null };
  } catch {
    return { auto, checked: null, newest: null };
  }
}

export const useUpdates = create<Updates>()(() => ({ ...remembered(), looking: false, failed: false }));
const { getState: get, setState: set } = useUpdates;

/** The newer version that is out, or null. */
export const useNewer = (): Release | null => useUpdates((s) => (s.newest && isNewer(s.newest.version, own) ? s.newest : null));

export function setAuto(auto: boolean): void {
  set({ auto });
  keep(KEYS.auto, auto ? "on" : "off");
}

/** Asks GitHub. `quiet`: nobody asked for it, so no answer is nothing to speak of. */
export async function look(quiet = false): Promise<void> {
  if (get().looking) return;
  set({ looking: true, failed: false });
  try {
    const answer = await fetch(RELEASES, { headers: { accept: "application/vnd.github+json" }, credentials: "omit", referrerPolicy: "no-referrer", cache: "no-store", signal: AbortSignal.timeout(PATIENCE) });
    if (!answer.ok) throw new Error(`GitHub answered ${answer.status}`);
    const newest = newestOf(await answer.json());
    const checked = Date.now();
    set({ checked, newest, looking: false });
    keep(KEYS.last, JSON.stringify({ at: checked, ...newest }));
  } catch {
    set({ looking: false, failed: !quiet });
  }
}

/** When a quiet look was last tried, in this run: one without an answer isn't tried again right away. */
let tried = 0;
function lookOnceADay(): void {
  const now = Date.now();
  // A clock that was set back doesn't stop it for good.
  const recent = (at: number) => at <= now && now - at < DAY;
  if (!get().auto || !navigator.onLine || recent(get().checked ?? 0) || recent(tried)) return;
  tried = now;
  void look(true);
}

/** The quiet look, in the released desktop app. Tomada Dev and the demo have no releases to wait for. */
export function useDailyLook(): void {
  useEffect(() => {
    if (!isTauri() || devApp) return undefined;
    const first = setTimeout(lookOnceADay, AFTER_START);
    const then = setInterval(lookOnceADay, HOUR);
    return () => {
      clearTimeout(first);
      clearInterval(then);
    };
  }, []);
}

/** For tests: as a new start would have it. */
export function restartUpdates(): void {
  tried = 0;
  set({ ...remembered(), looking: false, failed: false });
}
