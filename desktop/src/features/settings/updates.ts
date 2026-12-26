import { useEffect } from "react";
import { create } from "zustand";
import { version as own } from "../../../package.json";
import { devApp } from "../../devApp";
import { isMac } from "../../platform";
import { usePreview } from "../preview/store";
import { isTauri, openDownload, updateDownload, updateInstall, updatePossible, updateStop, type UpdateProblem } from "../../adapter/host/host";

/*
 * Whether a newer Tomada is out, from the list of releases GitHub gives anyone. The request carries nothing of the
 * person's. What it answers is someone else's text, shown as text. Nothing is downloaded or installed until the person
 * says so, once (update); where from, and whose signature it must have, only src-tauri/src/update.rs knows.
 */

const RELEASES = "https://api.github.com/repos/Timmyy3000/tomada/releases?per_page=20";
/** The quiet look: this long after the last one, and this long after the start, which has better things to do (ms). */
const DAY = 24 * 60 * 60 * 1000;
const AFTER_START = 15_000;
/** A Tomada left open for days asks itself this often whether it is time. */
const HOUR = 60 * 60 * 1000;
const PATIENCE = 10_000;
/** The last changes have this long to be saved before a restart (ms). */
const SAVING = 10_000;
/** Put off, a version is offered in the top bar again after this long (ms). Settings has it all the time. */
const LATER = 7 * DAY;
const KEYS = { auto: "tomada.updates.auto", last: "tomada.updates.last", later: "tomada.updates.later" };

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
  /** The version before this one, whose installer is the way back. */
  before: string | null;
  /** This Tomada can update itself. Else the person's browser downloads the installer. */
  possible: boolean;
  /** The version the person put off, and until when (ms). */
  later: { version: string; until: number } | null;
  /** An update the person asked for. */
  step: Step | null;
}
export type Step = { version: string } & (
  | { at: "loading"; percent: number }
  /**
   * Here and checked, and the person says when: something is under way, or they went on working. `left`: what couldn't
   * be saved. `trouble`: Windows didn't start it, or there is no room for it.
   */
  | { at: "ready"; left?: string; trouble?: "refused" | "full" }
  | { at: "installing" }
  | { at: "failed"; why: "offline" | "missing" | "wrong" }
  /** The browser downloads the installer, and the person opens it. */
  | { at: "byhand" }
);
/** What the project's side has to say before Tomada closes (state/store.ts). */
export interface Way {
  /** Saves what is typed and under way, and says what can't be saved. */
  settle: () => Promise<string | null>;
  /** What must end first. */
  busy: () => string | null;
  /** What a restart would lose for good. */
  unsent: () => string | null;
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

/** Whether a release has a file for this computer: now and then one is out for Windows alone. */
const fits = (version: string, assets: unknown): boolean =>
  !Array.isArray(assets) || assets.some((a: { name?: unknown }) => a?.name === `Tomada_${version}_${isMac ? "aarch64.dmg" : "x64-setup.exe"}`);

/** The newest version in GitHub's answer for this computer, by its number. Every release is a pre-release there while Tomada is in alpha. */
export function newestOf(answer: unknown): Release | null {
  if (!Array.isArray(answer)) throw new Error("not a list of releases");
  let newest: Release | null = null;
  for (const r of answer as { tag_name?: unknown; draft?: unknown; body?: unknown; assets?: unknown }[]) {
    const version = typeof r?.tag_name === "string" && r.tag_name.startsWith("v") ? r.tag_name.slice(1) : "";
    if (r?.draft || !parts(version) || !fits(version, r.assets) || (newest && !isNewer(version, newest.version))) continue;
    newest = { version, says: inBrief(typeof r.body === "string" ? r.body : "") };
  }
  return newest;
}

/** The newest version in GitHub's answer that is older than this one. */
function olderIn(answer: unknown): string | null {
  const older = (answer as { tag_name?: unknown }[]).filter((r) => typeof r?.tag_name === "string" && r.tag_name.startsWith("v") && isNewer(own, r.tag_name.slice(1)));
  return newestOf(older)?.version ?? null;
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

function putOff(): Updates["later"] {
  try {
    const { version, until } = JSON.parse(read(KEYS.later) ?? "") as { version: unknown; until: unknown };
    return typeof version === "string" && typeof until === "number" ? { version, until } : null;
  } catch {
    return null;
  }
}

const fresh = { looking: false, failed: false, before: null, possible: false, step: null };
export const useUpdates = create<Updates>()(() => ({ ...remembered(), ...fresh, later: putOff() }));
const { getState: get, setState: set } = useUpdates;

/** The newer version that is out, or null. */
export const useNewer = (): Release | null => useUpdates((s) => (s.newest && isNewer(s.newest.version, own) ? s.newest : null));

/** Downloading, or here to be installed: Tomada's own business until it is done or dropped. */
const underWay = (step: Step | null): boolean => !!step && step.at !== "failed" && step.at !== "byhand";

/** The version to show: the one on its way, whatever GitHub says since, or else the newer one that is out. */
export function useShown(): Release | null {
  const newer = useNewer();
  const going = useUpdates((s) => (underWay(s.step) ? s.step!.version : null));
  return going && going !== newer?.version ? { version: going, says: "" } : newer;
}

/** The version the top bar offers: the same, unless it was put off. */
export function useOffer(): Release | null {
  const shown = useShown();
  const away = useUpdates((s) => !underWay(s.step) && s.later?.version === shown?.version && Date.now() < (s.later?.until ?? 0));
  return away ? null : shown;
}

/** Not now: what was downloaded goes, and the top bar offers it again after a while. */
export function later(version: string): void {
  dropUpdate();
  const until = Date.now() + LATER;
  set({ later: { version, until } });
  keep(KEYS.later, JSON.stringify({ version, until }));
}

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
    const all: unknown = await answer.json();
    const newest = newestOf(all);
    const checked = Date.now();
    set({ checked, newest, looking: false, before: olderIn(all) });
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
    void learnPossible();
    const first = setTimeout(lookOnceADay, AFTER_START);
    const then = setInterval(lookOnceADay, HOUR);
    return () => {
      clearTimeout(first);
      clearInterval(then);
    };
  }, []);
}

/** Asked once: it can't change while Tomada runs. */
export const learnPossible = (): Promise<void> => updatePossible().then((possible) => set({ possible: possible && !devApp }));

/** Has the browser download the installer of `version`, for the person to open. Rejects when there is no browser to ask. */
export async function byHand(version: string): Promise<void> {
  await openDownload(version);
  // One that was downloaded here is of no use any more.
  if (get().step?.at === "ready") void updateStop().catch(() => {});
  set({ step: { version, at: "byhand" } });
}

/** Counts the downloads: one that was stopped has nothing more to say. */
let attempt = 0;

/**
 * Whether the person does anything else in Tomada from now on, until `end`. What they press while the update's card is
 * there is on it or closes it, and doesn't count.
 */
function watchWork(): { worked: () => boolean; end: () => void } {
  let worked = false;
  const on = (e: Event) => {
    const { key } = e as KeyboardEvent;
    const at = e.target instanceof Element ? e.target : null;
    // A press without a pointer is a screen reader's or a key's, which was heard already.
    if (e.type === "click" && (e as MouseEvent).detail > 0) return;
    // With the keyboard on the card, S still splits a clip.
    const its = key === undefined ? document.querySelector("[data-update-card]") || at?.closest("[data-update]") : ["Escape", "Tab", "Shift"].includes(key) || ((key === "Enter" || key === " ") && at?.closest("[data-update] button"));
    if (!its) worked = true;
  };
  const kinds = ["pointerdown", "keydown", "click", "drop"] as const;
  for (const kind of kinds) window.addEventListener(kind, on, true);
  return { worked: () => worked, end: () => kinds.forEach((kind) => window.removeEventListener(kind, on, true)) };
}

/**
 * All of an update, at the person's one word: downloads the installer of `version`, checks it and installs it. Someone
 * who went on working meanwhile is asked first, and so is someone with something unsent, or who has left the editor or
 * watches the film in its small window.
 */
export async function update(version: string, way: Way): Promise<void> {
  if (underWay(get().step)) return;
  const at = ++attempt;
  // Wanted after all: what comes of it has its place in the top bar.
  set({ later: null });
  keep(KEYS.later, "");
  set({ step: { version, at: "loading", percent: 0 } });
  /** Whether it is still this one: stopped, it is nobody's. */
  const mine = () => at === attempt && get().step?.at === "loading";
  const watch = watchWork();
  try {
    await updateDownload(version, (percent) => mine() && set({ step: { version, at: "loading", percent } }));
    if (!mine()) return;
    set({ step: { version, at: "ready" } });
  } catch (e) {
    const why = e as UpdateProblem;
    if (mine()) set({ step: why === "stopped" ? null : { version, at: "failed", why: why === "offline" || why === "wrong" ? why : "missing" } });
    return;
  } finally {
    watch.end();
  }
  if (!watch.worked() && !way.unsent() && !document.hidden && !usePreview.getState().small) await install(way);
}

/** Stops the download, or throws away what was downloaded. */
export function dropUpdate(): void {
  attempt++;
  set({ step: null });
  void updateStop().catch(() => {});
}

/** Installs what was downloaded, which closes Tomada and opens it again. With something under way it stays "ready". */
export async function install({ settle, busy }: Way): Promise<void> {
  const step = get().step;
  // Asked before anything is saved: half a number typed while an export runs stays in its field.
  if (step?.at !== "ready") return;
  if (busy()) return set({ step: { version: step.version, at: "ready" } });
  const { version } = step;
  set({ step: { version, at: "installing" } });
  const slow = new Promise<"slow">((r) => setTimeout(() => r("slow"), SAVING));
  const left = await Promise.race([settle(), slow]).catch(() => "slow" as const);
  if (left !== null) return set({ step: { version, at: "ready", left: left === "slow" ? "Your last change isn’t saved yet." : `“${left}” can’t be saved as it is. Change it or clear it first.` } });
  if (busy()) return set({ step: { version, at: "ready" } });
  // Still here afterwards: it wasn't started. The download is kept.
  await updateInstall().catch((why: UpdateProblem) => set({ step: { version, at: "ready", trouble: why === "full" ? "full" : "refused" } }));
}

/** For tests: as a new start would have it. */
export function restartUpdates(): void {
  tried = 0;
  set({ ...remembered(), ...fresh, later: putOff() });
}
