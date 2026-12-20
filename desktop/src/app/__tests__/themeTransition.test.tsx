import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext, type Theme } from "../../state/store";
import { ThemeSync } from "../App";
import { THEME_WAVE_CLASS, useSwitchTheme } from "../themeTransition";

type Doc = { startViewTransition?: unknown };
const root = document.documentElement;

function Toggles() {
  const switchTheme = useSwitchTheme();
  return (
    <>
      {(["light", "dark", "system"] as Theme[]).map((t) => (
        <button key={t} type="button" onClick={() => switchTheme(t)}>
          {t}
        </button>
      ))}
    </>
  );
}

const setup = (theme: Theme = "light") => {
  const store = createEditorStore(new FixtureClient(), { theme });
  render(
    <StoreContext.Provider value={store}>
      <ThemeSync />
      <Toggles />
    </StoreContext.Provider>,
  );
  return store;
};

const mockMedia = (matches: Record<string, boolean>) => {
  window.matchMedia = vi.fn((query: string) => ({ matches: matches[query] ?? false, media: query })) as unknown as typeof window.matchMedia;
};

/**
 * Follows the spec for ordering: starting a transition skips the running one, and an
 * update callback runs once, always on a later task, including when its transition is
 * skipped. With `hold`, callbacks wait until `release()`, so a test can leave one pending.
 */
function fakeViewTransitions({ hold = false } = {}) {
  const started: { skipped: boolean; waveDuringUpdate?: boolean }[] = [];
  const held: (() => void)[] = [];
  const later = (fn: () => void) => (hold ? held.push(fn) : setTimeout(fn, 0));
  let current: { skip(): void } | null = null;
  (document as unknown as Doc).startViewTransition = vi.fn((update: () => void) => {
    current?.skip();
    let called = false;
    let resolve!: () => void;
    const finished = new Promise<void>((r) => (resolve = r));
    const record: (typeof started)[number] = { skipped: false };
    const run = () => {
      if (called) return;
      called = true;
      record.waveDuringUpdate = root.classList.contains(THEME_WAVE_CLASS);
      update();
    };
    let skipped = false;
    const t = {
      skip() {
        if (skipped) return;
        skipped = record.skipped = true;
        later(() => {
          run();
          resolve();
        });
      },
    };
    current = t;
    started.push(record);
    later(() => {
      run();
      setTimeout(resolve, 0);
    });
    return { finished, ready: Promise.resolve(), skipTransition: () => t.skip() };
  });
  return {
    started,
    release: () => {
      while (held.length) held.shift()!();
    },
  };
}

const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));

beforeEach(() => {
  root.removeAttribute("data-theme");
  root.classList.remove(THEME_WAVE_CLASS);
});
afterEach(() => {
  delete (document as unknown as Doc).startViewTransition;
  delete (window as { matchMedia?: unknown }).matchMedia;
});

describe("theme transition", () => {
  it("switches at once without View Transitions support", async () => {
    const user = userEvent.setup();
    const store = setup("light");
    expect((document as unknown as Doc).startViewTransition).toBeUndefined();
    await user.click(screen.getByRole("button", { name: "dark" }));
    expect(store.getState().theme).toBe("dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.classList.contains(THEME_WAVE_CLASS)).toBe(false);
  });

  it("switches at once with reduced motion, even when supported", async () => {
    const user = userEvent.setup();
    mockMedia({ "(prefers-reduced-motion: reduce)": true });
    fakeViewTransitions();
    const store = setup("dark");
    await user.click(screen.getByRole("button", { name: "light" }));
    expect((document as unknown as Doc).startViewTransition).not.toHaveBeenCalled();
    expect(store.getState().theme).toBe("light");
    expect(root.getAttribute("data-theme")).toBe("light");
  });

  it("animates a real change inside a view transition and cleans up after", async () => {
    const user = userEvent.setup();
    const { started } = fakeViewTransitions();
    const store = setup("light");
    await user.click(screen.getByRole("button", { name: "dark" }));
    expect((document as unknown as Doc).startViewTransition).toHaveBeenCalledTimes(1);
    expect(started[0]?.waveDuringUpdate).toBe(true);
    await settle();
    expect(store.getState().theme).toBe("dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.classList.contains(THEME_WAVE_CLASS)).toBe(false);
  });

  it("doesn't animate a change that keeps the same look", async () => {
    const user = userEvent.setup();
    mockMedia({ "(prefers-color-scheme: dark)": false });
    fakeViewTransitions();
    const store = setup("light");
    await user.click(screen.getByRole("button", { name: "system" }));
    expect((document as unknown as Doc).startViewTransition).not.toHaveBeenCalled();
    expect(store.getState().theme).toBe("system");
  });

  it("rapid toggles in one tick end on the last theme with no overlay left behind", async () => {
    const { started } = fakeViewTransitions();
    const store = setup("light");
    const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
    // No callback has run between these clicks, so later ones see a stale store.
    click("dark");
    click("light");
    click("dark");
    click("light");
    expect(started.length).toBeGreaterThan(0);
    await settle();
    expect(store.getState().theme).toBe("light");
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.classList.contains(THEME_WAVE_CLASS)).toBe(false);
  });

  it("a skipped transition's late callback can't undo a later instant switch", async () => {
    const vt = fakeViewTransitions({ hold: true });
    const store = setup("light");
    // Animated, callback pending.
    fireEvent.click(screen.getByRole("button", { name: "dark" }));
    expect(vt.started).toHaveLength(1);
    // The store still says light, so this one is instant, and it skips the first.
    fireEvent.click(screen.getByRole("button", { name: "light" }));
    expect(vt.started[0]?.skipped).toBe(true);
    expect(root.getAttribute("data-theme")).toBe("light");
    // The skipped transition's callback lands afterwards and must not win.
    await act(async () => vt.release());
    await settle();
    expect(store.getState().theme).toBe("light");
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.classList.contains(THEME_WAVE_CLASS)).toBe(false);
  });

  it("a reduced-motion switch during a running wave cancels it and wins", async () => {
    const vt = fakeViewTransitions({ hold: true });
    const store = setup("light");
    fireEvent.click(screen.getByRole("button", { name: "dark" }));
    expect(vt.started).toHaveLength(1);
    expect(vt.started[0]?.skipped).toBe(false);
    mockMedia({ "(prefers-reduced-motion: reduce)": true });
    fireEvent.click(screen.getByRole("button", { name: "light" }));
    // The wave is still pending here; the instant switch must cancel it and apply at once.
    expect(vt.started[0]?.skipped).toBe(true);
    expect(vt.started).toHaveLength(1);
    expect(root.getAttribute("data-theme")).toBe("light");
    await act(async () => vt.release());
    await settle();
    expect(store.getState().theme).toBe("light");
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.classList.contains(THEME_WAVE_CLASS)).toBe(false);
  });
});
