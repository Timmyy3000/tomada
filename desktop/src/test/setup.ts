import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";
import { cleanup } from "@testing-library/react";
import { useLayout } from "../app/layout/store";
import { forgetUnplayable } from "../adapter/playability";

// The layout store is app-wide; start every test from the default layout and empty storage.
afterEach(() => {
  cleanup();
  useLayout.getState().reset();
  try {
    window.localStorage.clear();
  } catch {
    // storage unavailable
  }
  forgetUnplayable();
});

// jsdom has no media playback; keep calls harmless and observable.
Object.defineProperty(HTMLMediaElement.prototype, "play", { configurable: true, value: () => Promise.resolve() });
Object.defineProperty(HTMLMediaElement.prototype, "pause", { configurable: true, value: () => {} });
Object.defineProperty(HTMLMediaElement.prototype, "load", { configurable: true, value: () => {} });
if (!("ResizeObserver" in globalThis)) {
  (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
