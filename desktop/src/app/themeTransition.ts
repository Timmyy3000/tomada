import { useCallback, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import { useEditorApi, type Theme } from "../state/store";

/** Class on <html> while the theme wave runs; global.css scopes the view-transition styles to it. */
export const THEME_WAVE_CLASS = "theme-wave";

const media = (query: string) => (typeof window !== "undefined" && window.matchMedia?.(query).matches) || false;
export const resolvesDark = (theme: Theme) => theme === "dark" || (theme === "system" && media("(prefers-color-scheme: dark)"));

const DARK = "(prefers-color-scheme: dark)";
function subscribeDark(changed: () => void): () => void {
  const list = typeof window === "undefined" ? undefined : window.matchMedia?.(DARK);
  list?.addEventListener("change", changed);
  return () => list?.removeEventListener("change", changed);
}
/** resolvesDark that re-renders when the OS appearance flips under Follow system. */
export function useResolvedDark(theme: Theme): boolean {
  const osDark = useSyncExternalStore(subscribeDark, () => media(DARK), () => false);
  return theme === "dark" || (theme === "system" && osDark);
}

type Transition = { finished: Promise<unknown>; ready?: Promise<unknown>; skipTransition(): void };
type StartViewTransition = (update: () => void) => Transition;

let active: Transition | null = null;
let latest: (() => void) | null = null;

/**
 * Applies a theme change, revealing the new theme with a wave rising from the bottom
 * (a view transition masked in global.css). Switches instantly when the look doesn't
 * change, with reduced motion, or without View Transitions support.
 *
 * Rapid calls: a new call skips the running transition, and every update callback
 * applies the most recent request, so the final theme always matches the last call.
 */
export function switchTheme(apply: () => void, animate = true) {
  latest = apply;
  const doc = document as Document & { startViewTransition?: StartViewTransition };
  if (!animate || typeof doc.startViewTransition !== "function" || media("(prefers-reduced-motion: reduce)")) {
    active?.skipTransition();
    apply();
    return;
  }
  active?.skipTransition();
  const root = document.documentElement;
  root.classList.add(THEME_WAVE_CLASS);
  const transition = doc.startViewTransition(() => latest?.());
  active = transition;
  // A skipped transition rejects `ready`; that is expected here, not an error.
  transition.ready?.catch(() => {});
  const done = () => {
    if (active !== transition) return;
    active = null;
    root.classList.remove(THEME_WAVE_CLASS);
  };
  transition.finished.then(done, done);
}

/** Theme setter for the toggles: commits the store change inside the transition so both snapshots are whole. */
export function useSwitchTheme() {
  const api = useEditorApi();
  return useCallback(
    (next: Theme) => {
      const animate = resolvesDark(api.getState().theme) !== resolvesDark(next);
      switchTheme(() => flushSync(() => api.getState().setTheme(next)), animate);
    },
    [api],
  );
}
